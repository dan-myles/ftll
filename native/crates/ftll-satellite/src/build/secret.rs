//! Secret commands use one pipe for both streams. Nothing unsanitized reaches a file, lane or
//! reply. Keep a bounded buffer through EOF so reads cannot split a value past the scrubber.
use super::host::{Exit, end_group};
use ftll_link::{Link, LinkError};
use ftll_protocol::{
    ErrorCode, RpcError,
    build::{Reply, Start},
    machine::Uplink,
    secret::{Environment, scrub},
};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
};
use zeroize::Zeroizing;

const LIMIT: usize = 1024 * 1024;
const UNREACHABLE: &str = "The construct isn't reachable. FTLL can't use the requested secrets.";

async fn capture(mut pipe: tokio::net::UnixStream) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::new());
    let mut buf = Zeroizing::new([0u8; 16384]);
    loop {
        let n = pipe.read(&mut *buf).await?;
        if n == 0 {
            return Ok(bytes);
        }
        let take = (LIMIT + 1 - bytes.len()).min(n);
        bytes.extend_from_slice(&buf[..take]);
    }
}

struct Output {
    exit: Exit,
    text: String,
    truncated: bool,
}

async fn run(
    mut command: tokio::process::Command,
    env: Environment,
    timeout: u64,
    mut stop: watch::Receiver<bool>,
) -> io::Result<Output> {
    use std::os::fd::OwnedFd;
    let (reader, writer) = std::os::unix::net::UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    let pipe = tokio::net::UnixStream::from_std(reader)?;
    if *stop.borrow() {
        return Ok(Output {
            exit: Exit::Stopped,
            text: String::new(),
            truncated: false,
        });
    }
    let mut child = command
        .envs(env.iter().map(|(var, value)| (var, value.expose())))
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(OwnedFd::from(writer.try_clone()?))
        .stderr(OwnedFd::from(writer))
        .kill_on_drop(true)
        .spawn()?;
    drop(command);
    let group = child.id();
    let output = capture(pipe);
    tokio::pin!(output);
    let mut bytes = None;
    let deadline = tokio::time::sleep(Duration::from_secs(timeout));
    tokio::pin!(deadline);
    let exit = loop {
        tokio::select! {
            data = &mut output, if bytes.is_none() => bytes = Some(data),
            status = child.wait() => {
                // A child that inherited these variables must not outlive the command.
                if let Some(pid) = group.and_then(|pid| i32::try_from(pid).ok()) {
                    let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), nix::sys::signal::SIGKILL);
                }
                break status?.code().map_or(Exit::Signal, Exit::Code)
            },
            _ = &mut deadline => {
                end_group(group, &mut child).await;
                break Exit::TimedOut;
            }
            _ = stop.changed() => {
                end_group(group, &mut child).await;
                break Exit::Stopped;
            }
        }
    };
    let raw = match bytes {
        Some(data) => data?,
        None => tokio::time::timeout(Duration::from_secs(2), output)
            .await
            .map_err(|_| io::Error::other("The command didn't close its output."))??,
    };
    if raw.len() > LIMIT {
        return Ok(Output {
            exit,
            text: "[output over 1 MiB withheld]".into(),
            truncated: true,
        });
    }
    let text = tokio::task::spawn_blocking(move || {
        let text = Zeroizing::new(String::from_utf8_lossy(&raw).into_owned());
        scrub(&text, env.values().map(|s| s.expose()))
    })
    .await
    .map_err(|_| io::Error::other("Could not scrub command output."))?;
    Ok(Output {
        exit,
        text,
        truncated: false,
    })
}

pub(super) async fn direct(
    cwd: &Path,
    line: &str,
    env: Environment,
    timeout: u64,
) -> Result<Reply, RpcError> {
    if !(1..=600).contains(&timeout)
        || line.len() > ftll_protocol::build::MAX_COMMAND
        || env.is_empty()
        || env.len() > ftll_protocol::build::MAX_ENV
    {
        return Err(RpcError::new(ErrorCode::BadRequest, "Invalid secret command."));
    }
    let mut command = tokio::process::Command::new("/bin/sh");
    command.current_dir(cwd).args(["-c", line]);
    let (_hold, stop) = watch::channel(false);
    let mut output = run(command, env, timeout, stop)
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "Could not run the command with secrets."))?;
    let code = match output.exit {
        Exit::Code(code) => Some(code),
        Exit::TimedOut => return Err(RpcError::new(ErrorCode::Expired, "The secret command timed out.")),
        _ => None,
    };
    // Even control characters expand at most sixfold in the JSON tool result.
    let end = output.text.floor_char_boundary(10 * 1024);
    output.truncated |= output.text.len() > end;
    output.text.truncate(end);
    Ok(Reply::SecretOutput {
        code,
        output: output.text,
        truncated: output.truncated,
    })
}

pub(super) async fn build(
    start: &Start,
    cwd: &Path,
    log: &Path,
    link: Option<&Link>,
    stop: watch::Receiver<bool>,
) -> io::Result<Exit> {
    let link = link.ok_or_else(|| io::Error::other(UNREACHABLE))?;
    let env: Environment = link
        .request_within(
            &Uplink::BuildSecrets {
                build: start.build.clone(),
            },
            Duration::from_secs(30),
        )
        .await
        .map_err(|error| match error {
            LinkError::Remote(error) => io::Error::other(error.message),
            _ => io::Error::other(UNREACHABLE),
        })?;
    let mut command = tokio::process::Command::new("/bin/sh");
    command.current_dir(cwd).args(["-c", &start.spec.command]);
    for (key, value) in &start.spec.env {
        if value.starts_with("secret:") {
            if !env.contains_key(key) {
                return Err(io::Error::other("Missing secret for this build."));
            }
        } else {
            command.env(key, value);
        }
    }
    command.env("FTLL_BUILD", &start.build);
    let output = run(command, env, start.spec.timeout_secs, stop).await?;
    let mut file = tokio::fs::OpenOptions::new().append(true).open(log).await?;
    file.write_all(output.text.as_bytes()).await?;
    file.flush().await?;
    Ok(output.exit)
}
