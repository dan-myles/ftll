//! One terminal's PTY and the threads that serve it.
//!
//! `portable-pty` opens the PTY and starts the shell in a session of its own (`setsid`, the PTY
//! as its controlling terminal), on macOS, Linux and Windows (ConPTY). It keeps every `unsafe`
//! call in its own crate, which this workspace forbids; a direct `openpty`/`forkpty` would need
//! them here. Its reads and writes block, so each terminal has three OS threads of its own,
//! never a Tokio worker: one reads output into the history, one writes input from a bounded
//! channel, one waits for the shell to exit.
//!
//! Stopping a terminal hangs up its session: SIGHUP (and SIGCONT, for stopped jobs) to the
//! shell's process group and the terminal's foreground group, the PTY closed, then after a grace
//! period SIGKILL to both groups and to every process still in the shell's session.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ftll_protocol::terminal::{MAX_OUTPUT, Size, Status};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize};
use tokio::sync::mpsc;

use super::Term;

/// How long a stopped terminal's processes have to exit after the hangup.
const GRACE: Duration = Duration::from_secs(2);
/// How long the exit waits for the last output after the shell ends.
const DRAIN: Duration = Duration::from_secs(1);
/// Input chunks queued for the writer before senders wait.
const INPUT_QUEUE: usize = 64;

/// What a terminal runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Shell {
    /// The user's login shell (`$SHELL`, else the account's), as a login shell.
    #[default]
    Login,
    /// A program and its arguments (tests use `/bin/sh`).
    Program(Vec<String>),
}

/// The handles a running PTY leaves behind once its threads have what they need.
pub(crate) struct Pty {
    pub master: Box<dyn MasterPty + Send>,
    pub killer: Box<dyn ChildKiller + Send + Sync>,
    pub pid: Option<u32>,
    pub input: mpsc::Sender<Vec<u8>>,
    pub label: String,
}

fn size(size: Size) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Starts `shell` in `dir` on a new PTY and the threads that feed `term`. Blocking: call it from
/// the blocking pool.
pub(crate) fn spawn(shell: &Shell, dir: &Path, cells: Size, term: Arc<Term>) -> Result<Pty, String> {
    let system = portable_pty::native_pty_system();
    let pair = system
        .openpty(size(cells))
        .map_err(|error| format!("could not open a terminal: {error}"))?;
    let (mut command, label) = match shell {
        Shell::Login => {
            let command = CommandBuilder::new_default_prog();
            let label = Path::new(&command.get_shell())
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "shell".into());
            (command, label)
        }
        Shell::Program(argv) => {
            let Some((program, args)) = argv.split_first() else {
                return Err("no terminal program is configured".into());
            };
            let mut command = CommandBuilder::new(program);
            command.args(args);
            let label = Path::new(program)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| program.clone());
            (command, label)
        }
    };
    command.cwd(dir);
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "FTLL");
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| format!("could not start the shell: {error}"))?;
    // The child has its copy; ours would keep the PTY open after the shell exits.
    drop(pair.slave);
    let pid = child.process_id();
    let killer = child.clone_killer();
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| format!("could not read the terminal: {error}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| format!("could not write to the terminal: {error}"))?;
    let (input, queue) = mpsc::channel(INPUT_QUEUE);

    let read_term = term.clone();
    std::thread::Builder::new()
        .name("ftll-pty-read".into())
        .spawn(move || read(reader, read_term))
        .map_err(|error| error.to_string())?;
    std::thread::Builder::new()
        .name("ftll-pty-write".into())
        .spawn(move || write(writer, queue))
        .map_err(|error| error.to_string())?;
    let wait_term = term;
    std::thread::Builder::new()
        .name("ftll-pty-wait".into())
        .spawn(move || wait(child, wait_term))
        .map_err(|error| error.to_string())?;
    Ok(Pty {
        master: pair.master,
        killer,
        pid,
        input,
        label,
    })
}

fn read(mut reader: Box<dyn Read + Send>, term: Arc<Term>) {
    let mut buf = vec![0u8; MAX_OUTPUT];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => term.output(&buf[..n]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            // EIO once the last process holding the PTY's other end is gone.
            Err(_) => break,
        }
    }
    term.state.send_modify(|state| state.reader_done = true);
}

fn write(mut writer: Box<dyn Write + Send>, mut queue: mpsc::Receiver<Vec<u8>>) {
    while let Some(bytes) = queue.blocking_recv() {
        if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
            break;
        }
    }
}

fn wait(mut child: Box<dyn portable_pty::Child + Send + Sync>, term: Arc<Term>) {
    let status = child.wait();
    let code = match &status {
        Ok(status) if status.signal().is_none() => Some(status.exit_code() as i32),
        _ => None,
    };
    // Let the reader take the last of the output, so the exit comes after it.
    let mut reader = term.state.subscribe();
    let deadline = std::time::Instant::now() + DRAIN;
    while !reader.borrow_and_update().reader_done && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    term.state
        .send_modify(|state| state.status = Status::Exited { code });
}

pub(crate) fn resize(master: &dyn MasterPty, cells: Size) -> Result<(), String> {
    master.resize(size(cells)).map_err(|error| error.to_string())
}

/// The terminal's foreground process group, where the platform has one.
pub(crate) fn foreground(master: &dyn MasterPty) -> Option<i32> {
    #[cfg(unix)]
    {
        master.process_group_leader()
    }
    #[cfg(not(unix))]
    {
        let _ = master;
        None
    }
}

/// Tells the program in front that the window changed, so a full-screen one redraws.
pub(crate) fn redraw(foreground: Option<i32>) {
    #[cfg(unix)]
    if let Some(group) = foreground {
        let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(group), nix::sys::signal::SIGWINCH);
    }
    #[cfg(not(unix))]
    let _ = foreground;
}

/// Stops everything the terminal started, on a thread of its own: hang up, wait, then kill.
/// `master` is dropped after the hangup is sent, which closes the PTY.
pub(crate) fn stop(
    pid: Option<u32>,
    master: Option<Box<dyn MasterPty + Send>>,
    mut killer: Box<dyn ChildKiller + Send + Sync>,
    term: Arc<Term>,
) {
    let foreground = master.as_ref().and_then(|master| foreground(master.as_ref()));
    let _ = std::thread::Builder::new()
        .name("ftll-pty-stop".into())
        .spawn(move || {
            #[cfg(unix)]
            {
                use nix::sys::signal::{SIGCONT, SIGHUP, SIGKILL, killpg};
                use nix::unistd::Pid;
                let groups: Vec<i32> = pid.map(|pid| pid as i32).into_iter().chain(foreground).collect();
                let signal = |signal| {
                    for &group in &groups {
                        let _ = killpg(Pid::from_raw(group), signal);
                    }
                };
                signal(SIGHUP);
                signal(SIGCONT);
                drop(master);
                let exited = || matches!(term.state.borrow().status, Status::Exited { .. });
                let deadline = std::time::Instant::now() + GRACE;
                while !exited() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                signal(SIGKILL);
                // Jobs the shell put in groups of their own are still in its session.
                if let Some(session) = pid {
                    kill_session(session);
                }
                let _ = killer.kill();
            }
            #[cfg(not(unix))]
            {
                let _ = (pid, foreground);
                let _ = killer.kill();
                drop(master);
                let _ = term;
            }
        });
}

/// SIGKILL to every process in session `session` (the shell's pid, as its session leader).
#[cfg(unix)]
fn kill_session(session: u32) {
    let Ok(out) = std::process::Command::new("pgrep")
        .args(["-s", &session.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return;
    };
    for pid in String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .filter_map(|pid| pid.parse::<i32>().ok())
    {
        let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), nix::sys::signal::SIGKILL);
    }
}
