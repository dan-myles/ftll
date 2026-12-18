//! The watchdog that keeps `opencode serve` from outliving the daemon that started it.
//!
//! The daemon runs it as a child of its own (`ftll --watchdog`), in a process group of its own so
//! terminal signals for the daemon's group don't reach it, with a pipe on its stdin. The watchdog
//! starts the server as the leader of another new process group and waits for either:
//! - the pipe to reach end of file, which happens however the daemon ends, SIGKILL included; or
//! - the server to exit on its own.
//!
//! Either way it stops the whole group, TERM then KILL after a grace period, keeps at it until no
//! member is left, and only then exits. A launcher's children and tools that ignore TERM go too, and
//! whoever waits on the watchdog knows the old server is entirely gone before starting another.
//!
//! No shell is involved, so it works the same whatever `/bin/sh` is. Signals go through
//! `/bin/kill`, as this workspace allows no `unsafe`.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Set on the watchdog process; holds its [`Spec`] as JSON.
pub const SPEC_ENV: &str = "FTLL_OPENCODE_WATCHDOG";
/// Marks where the watchdog reports the server's pid. Anything else it may print before it (a test
/// harness's banner, when a test binary plays the watchdog) is skipped.
pub const PID_LINE: &str = "ftll-watchdog-pid ";
/// How long a stopped group gets between TERM and KILL.
pub const GRACE: Duration = Duration::from_secs(3);

/// What the watchdog runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub grace_ms: u64,
}

/// How to start a watchdog process: a program and the arguments that put it in watchdog mode.
#[derive(Debug, Clone)]
pub struct Launch(pub Vec<OsString>);

/// The binary this process runs, found the first time it is asked (as the first server starts,
/// before any update). On Linux `current_exe` reads `/proc/self/exe`, which names
/// `<path> (deleted)` once an update renamed a new build over it, so it isn't asked again. `None`
/// when it can't be found: there is no other binary to run in its place.
fn this_binary() -> Option<&'static PathBuf> {
    static EXE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().and_then(|exe| exe.canonicalize()).ok())
        .as_ref()
}

impl Default for Launch {
    /// This executable with `--watchdog`, as `ftll` handles it. Empty when this process can't tell
    /// which binary it runs: [`Launch::command`] then says so instead of starting another program.
    fn default() -> Self {
        match this_binary() {
            Some(exe) => Launch(vec![exe.clone().into_os_string(), "--watchdog".into()]),
            None => Launch(Vec::new()),
        }
    }
}

// OpenCode can use any provider's environment login before it serves integration.list.
// Pass only the shell, locale, temporary directory and network settings tools need.
// FTLL supplies the isolated XDG paths, config and tool secrets separately.
const RUNTIME: &[&str] = &[
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "TZ",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_COLLATE",
    "LC_MESSAGES",
    "LC_MONETARY",
    "LC_NUMERIC",
    "LC_TIME",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

impl Launch {
    /// The watchdog command for `spec`. It reports the server's pid (also its process group) on a
    /// [`PID_LINE`]; closing its stdin stops the server.
    pub fn command(&self, spec: &Spec) -> std::io::Result<tokio::process::Command> {
        let mut command = self.isolated_command(spec)?;
        command.envs(
            RUNTIME
                .iter()
                .filter_map(|name| std::env::var_os(name).map(|value| (name, value))),
        );
        Ok(command)
    }

    /// The same lifeline and process group with no inherited environment.
    /// A sibling service supplies its own home, path and runtime settings.
    pub fn isolated_command(&self, spec: &Spec) -> std::io::Result<tokio::process::Command> {
        let (program, prefix) = self.0.split_first().ok_or_else(|| {
            std::io::Error::other(
                "can't tell which binary this process runs, so OpenCode's watchdog can't start",
            )
        })?;
        let mut command = tokio::process::Command::new(program);
        command
            .args(prefix)
            .env_clear()
            .env(
                SPEC_ENV,
                serde_json::to_string(spec).map_err(std::io::Error::other)?,
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // A group of its own: a terminal's Ctrl-C reaches the daemon, which closes the lifeline,
        // instead of killing the watchdog before it can clean up.
        #[cfg(unix)]
        command.process_group(0);
        Ok(command)
    }
}

/// Signals every process in group `group`. False when none is left to signal.
pub fn signal_group(group: u32, signal: &str) -> bool {
    std::process::Command::new("kill")
        .args([signal, "--", &format!("-{group}")])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn group_alive(group: u32) -> bool {
    signal_group(group, "-0")
}

/// TERM to the whole group, then KILL once `grace` is up, until no member is left.
pub fn stop_group(group: u32, grace: Duration) {
    signal_group(group, "-TERM");
    let deadline = Instant::now() + grace;
    while group_alive(group) {
        if Instant::now() >= deadline {
            signal_group(group, "-KILL");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

enum Woke {
    Lifeline,
    Exited(Option<i32>),
}

/// The watchdog process, when this process was started as one (its [`SPEC_ENV`] is set). Returns
/// the exit code to end with.
pub fn run() -> i32 {
    let spec: Spec = match std::env::var(SPEC_ENV).map(|text| serde_json::from_str(&text)) {
        Ok(Ok(spec)) => spec,
        _ => {
            eprintln!("ftll watchdog: {SPEC_ENV} is missing or unreadable");
            return 2;
        }
    };
    #[cfg(unix)]
    let started = {
        use std::os::unix::process::CommandExt;
        std::process::Command::new(&spec.program)
            .args(&spec.args)
            .env_remove(SPEC_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .process_group(0)
            .spawn()
    };
    #[cfg(not(unix))]
    let started = std::process::Command::new(&spec.program)
        .args(&spec.args)
        .env_remove(SPEC_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    let mut server = match started {
        Ok(server) => server,
        Err(error) => {
            eprintln!(
                "ftll watchdog: could not start {}: {error}",
                spec.program.display()
            );
            return 127;
        }
    };
    let group = server.id();
    let mut stdout = std::io::stdout();
    if writeln!(stdout, "{PID_LINE}{group}")
        .and_then(|()| stdout.flush())
        .is_err()
    {
        let _ = server.kill();
    }

    let (woke, wakes) = std::sync::mpsc::channel();
    let lifeline = woke.clone();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = [0u8; 64];
        while matches!(stdin.read(&mut buffer), Ok(n) if n > 0) {}
        let _ = lifeline.send(Woke::Lifeline);
    });
    std::thread::spawn(move || {
        let code = server.wait().ok().and_then(|status| status.code());
        let _ = woke.send(Woke::Exited(code));
    });

    let first = wakes.recv().unwrap_or(Woke::Lifeline);
    stop_group(group, Duration::from_millis(spec.grace_ms));
    let code = match first {
        Woke::Exited(code) => code,
        Woke::Lifeline => match wakes.recv() {
            Ok(Woke::Exited(code)) => code,
            _ => None,
        },
    };
    code.unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_is_this_binary_found_once_and_never_a_name_on_the_path() {
        let exe = std::env::current_exe().unwrap().canonicalize().unwrap();
        let launch = Launch::default();
        assert_eq!(launch.0, vec![exe.into_os_string(), OsString::from("--watchdog")]);
        // The same path every time, however the file at it changes later.
        assert!(std::ptr::eq(this_binary().unwrap(), this_binary().unwrap()));
        let spec = Spec {
            program: PathBuf::from("opencode"),
            args: Vec::new(),
            grace_ms: 0,
        };
        let refused = Launch(Vec::new()).command(&spec).unwrap_err();
        assert!(
            refused.to_string().contains("can't tell which binary"),
            "{refused}"
        );
    }
}
