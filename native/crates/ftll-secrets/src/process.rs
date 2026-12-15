//! Running a vault's program: argv only (no shell), a request on stdin, bounded output and a
//! deadline. A program that hangs is killed and the call is [`SecretError::Unavailable`].

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::SecretError;

/// The most a program may print on either stream.
pub const MAX_OUTPUT: usize = 256 * 1024;

/// What a program said.
pub struct Output {
    /// The whole of stderr, for programs whose messages say more than an exit code.
    pub stderr: String,
    pub code: Option<i32>,
    /// Zeroed on drop: it may hold a value.
    pub stdout: Zeroizing<Vec<u8>>,
    /// The first line of stderr, trimmed and cut to 300 characters, for messages. A well-behaved
    /// program never prints a value there; this is still shown only in errors, never logged.
    pub hint: String,
}

/// Runs `argv` with `stdin` written to it, waiting at most `deadline`. `env` is added to this
/// process's environment and `scrub` removed from it.
pub fn run(
    argv: &[String],
    env: &[(String, String)],
    scrub: &[&str],
    stdin: &[u8],
    deadline: Duration,
) -> Result<Output, SecretError> {
    let (program, args) = argv.split_first().ok_or_else(|| SecretError::Unavailable {
        reason: "no vault program is configured".into(),
    })?;
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(key, value)| (key, value)));
    for name in scrub {
        command.env_remove(name);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| SecretError::Unavailable {
            reason: format!("couldn't start {program}: {error}"),
        })?;
    let mut input = child.stdin.take().expect("piped stdin");
    let stdin = Zeroizing::new(stdin.to_vec());
    let writer = std::thread::spawn(move || {
        // A program that exits without reading its input is fine.
        let _ = input.write_all(&stdin);
    });
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let reader = std::thread::spawn(move || bounded(stdout));
    let errors = std::thread::spawn(move || bounded(stderr));

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < deadline => {
                std::thread::sleep(Duration::from_millis(5).min(deadline / 10 + Duration::from_millis(1)))
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SecretError::Unavailable {
                    reason: format!("{program} didn't answer within {} s", deadline.as_secs()),
                });
            }
            Err(error) => {
                return Err(SecretError::Unavailable {
                    reason: format!("{program}: {error}"),
                });
            }
        }
    };
    let _ = writer.join();
    let stdout = reader.join().unwrap_or_else(|_| Ok(Zeroizing::new(Vec::new())));
    let stderr = errors.join().unwrap_or_else(|_| Ok(Zeroizing::new(Vec::new())));
    let too_long = || SecretError::Failed {
        reason: format!("{program} printed more than {MAX_OUTPUT} bytes"),
    };
    let stdout = stdout.map_err(|()| too_long())?;
    let stderr = stderr.map_err(|()| too_long())?;
    let hint: String = String::from_utf8_lossy(&stderr)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    Ok(Output {
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        code: status.code(),
        stdout,
        hint,
    })
}

/// Reads all of `stream`, or `Err` past [`MAX_OUTPUT`] (still draining it, so the child never
/// blocks on a full pipe).
fn bounded(mut stream: impl Read) -> Result<Zeroizing<Vec<u8>>, ()> {
    // Room for all of it up front, so growing never leaves a copy behind unzeroed.
    let mut out = Zeroizing::new(Vec::with_capacity(MAX_OUTPUT));
    let mut chunk = Zeroizing::new([0u8; 8192]);
    let mut over = false;
    loop {
        match stream.read(&mut chunk[..]) {
            Ok(0) | Err(_) => break,
            Ok(n) if out.len() + n <= MAX_OUTPUT && !over => out.extend_from_slice(&chunk[..n]),
            Ok(_) => over = true,
        }
    }
    if over { Err(()) } else { Ok(out) }
}
