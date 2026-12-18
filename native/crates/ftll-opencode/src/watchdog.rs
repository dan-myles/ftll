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
//!
//! D3: a daemon about to restart for an update can hand its server to the next one. It writes
//! [`HOLD`] on the lifeline; the watchdog binds a loopback port and answers [`HELD`]. When that
//! lifeline ends, it waits up to the asked time for a connection presenting the token, which is
//! the lifeline from then on (and answers further holds). No connection in time stops the group
//! as before; a [`UNHOLD`] before the end takes the hold back.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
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
// D3
/// `hold <seconds> <token>` on the lifeline: keep the server when the lifeline ends.
pub const HOLD: &str = "hold";
/// The answer to a hold: `held <port>`, the loopback port the next daemon connects to.
pub const HELD: &str = "held ";
/// Takes a hold back: the lifeline's end stops the server again.
pub const UNHOLD: &str = "unhold";
/// The answer to a connection that presented the token.
pub const ADOPTED: &str = "ok";
/// How long a connection gets to present its token.
const TOKEN_WAIT: Duration = Duration::from_secs(2);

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
pub(crate) const RUNTIME: &[&str] = &[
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
    // D3
    /// The lifeline ended under a hold: wait on `listener` for the next daemon.
    Released(Hold),
}

// D3
/// A hold taken: where the next daemon connects, the token it presents and how long it has.
struct Hold {
    listener: TcpListener,
    token: String,
    wait: Duration,
}

/// Reads a lifeline until it ends, answering holds on `answers`. Reports the end, and whether a
/// hold stood then.
fn follow(lifeline: impl BufRead, mut answers: impl Write, woke: &std::sync::mpsc::Sender<Woke>) {
    let mut held = None;
    for line in lifeline.split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line);
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some(HOLD), Some(secs), Some(token)) => {
                let Ok(secs) = secs.parse::<u64>() else { continue };
                let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                    .and_then(|listener| Ok((listener.local_addr()?.port(), listener)));
                let said = match &bound {
                    Ok((port, _)) => format!("{HELD}{port}"),
                    Err(_) => "refused".to_owned(),
                };
                if writeln!(answers, "{said}").and_then(|()| answers.flush()).is_ok()
                    && let Ok((_, listener)) = bound
                {
                    held = Some(Hold {
                        listener,
                        token: token.to_owned(),
                        wait: Duration::from_secs(secs),
                    });
                }
            }
            (Some(UNHOLD), None, None) => held = None,
            _ => {}
        }
    }
    let _ = woke.send(held.map_or(Woke::Lifeline, Woke::Released));
}

/// Waits for the next daemon on a hold's port. The first connection that presents the token is
/// the lifeline from then on; none within the hold's time ends it.
fn adopt(hold: Hold, woke: std::sync::mpsc::Sender<Woke>) {
    let deadline = Instant::now() + hold.wait;
    if hold.listener.set_nonblocking(true).is_err() {
        let _ = woke.send(Woke::Lifeline);
        return;
    }
    while Instant::now() < deadline {
        match hold.listener.accept() {
            Ok((stream, _)) => {
                if let Some(stream) = presented(stream, &hold.token)
                    && let Ok(answers) = stream.try_clone()
                {
                    drop(hold.listener);
                    follow(BufReader::new(stream), answers, &woke);
                    return;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let _ = woke.send(Woke::Lifeline);
}

/// `stream`, if it sends `token` and a newline within [`TOKEN_WAIT`]; answered [`ADOPTED`].
fn presented(stream: TcpStream, token: &str) -> Option<TcpStream> {
    // Accepted sockets can inherit the listener's non-blocking mode.
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(TOKEN_WAIT)).ok()?;
    let mut line = Vec::new();
    // Byte by byte, so nothing after the newline is taken from the lifeline that follows.
    let mut byte = [0u8; 1];
    while line.len() <= token.len() {
        match (&stream).read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => line.push(byte[0]),
            _ => return None,
        }
    }
    let same = line.len() == token.len()
        && line
            .iter()
            .zip(token.as_bytes())
            .fold(0u8, |differ, (a, b)| differ | (a ^ b))
            == 0;
    if !same {
        return None;
    }
    stream.set_read_timeout(None).ok()?;
    writeln!(&stream, "{ADOPTED}").ok()?;
    Some(stream)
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
        follow(std::io::stdin().lock(), std::io::stdout(), &lifeline);
    });
    let exited = woke.clone();
    std::thread::spawn(move || {
        let code = server.wait().ok().and_then(|status| status.code());
        let _ = exited.send(Woke::Exited(code));
    });

    let first = loop {
        match wakes.recv().unwrap_or(Woke::Lifeline) {
            Woke::Released(hold) => {
                let woke = woke.clone();
                std::thread::spawn(move || adopt(hold, woke));
            }
            other => break other,
        }
    };
    stop_group(group, Duration::from_millis(spec.grace_ms));
    let code = match first {
        Woke::Exited(code) => code,
        _ => loop {
            match wakes.recv() {
                Ok(Woke::Exited(code)) => break code,
                Ok(_) => {}
                Err(_) => break None,
            }
        },
    };
    code.unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D3's wire between builds: an older watchdog keeps its server for a newer daemon that asks
    /// in this form, and only a connection presenting the token takes it over.
    #[test]
    fn a_held_server_goes_only_to_the_connection_with_the_token() {
        let token = "ab".repeat(32);
        let (woke, wakes) = std::sync::mpsc::channel();
        let mut answers = Vec::new();
        let lifeline = format!("{HOLD} 60 {token}\n");
        follow(lifeline.as_bytes(), &mut answers, &woke);
        let said = String::from_utf8(answers).unwrap();
        let port: u16 = said.trim().strip_prefix(HELD).unwrap().parse().unwrap();
        let Ok(Woke::Released(hold)) = wakes.recv() else {
            panic!("the lifeline's end released the hold")
        };
        std::thread::spawn(move || adopt(hold, woke));

        let answer = |sent: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
            stream.write_all(sent.as_bytes()).unwrap();
            let mut said = String::new();
            let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut said);
            (stream, said)
        };
        let (_, refused) = answer(&format!("{}\n", "cd".repeat(32)));
        assert_eq!(refused, "", "a wrong token is hung up on");
        let (adopter, taken) = answer(&format!("{token}\n"));
        assert_eq!(taken.trim(), ADOPTED);
        assert!(
            wakes.try_recv().is_err(),
            "the server is kept while the adopter's lifeline is open"
        );
        drop(adopter);
        assert!(matches!(
            wakes.recv_timeout(Duration::from_secs(60)),
            Ok(Woke::Lifeline)
        ));
    }
}
