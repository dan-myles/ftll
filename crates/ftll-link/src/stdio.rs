//! A link over a process's standard input and output.
//!
//! The satellite end is [`current`]: `ftll satellite --stdio`, started over SSH, speaks the link
//! on its own stdin and stdout. The commander end is a [`CommandDialer`]: it starts `ssh … ftll
//! satellite --stdio` and links over the child's pipes. What the child says on stderr is kept in
//! a [`Said`] (its last few lines), so a link that never came up can say why: SSH's "Permission
//! denied", or the satellite's own last words.

use std::ffi::OsString;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use tokio::io::AsyncBufReadExt;

use super::{Dialer, Stream, io};

/// The satellite end: this process's stdin and stdout. Nothing else may write to stdout
/// while the link is up; log to stderr.
pub fn current() -> Stream {
    Stream::new(tokio::io::stdin(), tokio::io::stdout(), "stdio")
}

/// The most of a child's stderr a [`Said`] keeps, in bytes: its last lines.
pub const SAID: usize = 4096;
/// The longest stderr line kept, in bytes; longer ones are cut.
const LINE: usize = 1024;

/// The last lines a dialed child wrote to stderr, newest last, at most [`SAID`] bytes. Each dial
/// starts it over.
#[derive(Debug, Clone, Default)]
pub struct Said(Arc<Mutex<String>>);

impl Said {
    /// What the child last said, trimmed.
    pub fn text(&self) -> String {
        self.lock().trim().to_owned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, String> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn clear(&self) {
        self.lock().clear();
    }

    fn push(&self, line: &str) {
        let mut line = line.trim_end();
        if line.len() > LINE {
            let mut cut = LINE;
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            line = &line[..cut];
        }
        let mut said = self.lock();
        said.push_str(line);
        said.push('\n');
        if said.len() > SAID {
            // Drop whole lines from the front until it fits.
            let over = said.len() - SAID;
            let cut = said.as_bytes()[over..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(said.len(), |at| over + at + 1);
            said.drain(..cut);
        }
    }
}

/// The commander end: starts `program args…` and links over its stdin and stdout, such as
/// `ssh host ftll satellite --stdio`. The child is killed when the link ends. Its stderr is
/// inherited so its logs stay visible, unless [`CommandDialer::keep_said`] keeps it instead.
#[derive(Debug, Clone)]
pub struct CommandDialer {
    pub program: OsString,
    pub args: Vec<OsString>,
    // SSH bootstrap (P2)
    /// Variables set for the child, beside this process's own.
    pub env: Vec<(OsString, OsString)>,
    /// What the stream's peer is called; the command line when `None`.
    pub peer: Option<String>,
    said: Option<Said>,
}

impl CommandDialer {
    pub fn new(program: impl Into<OsString>, args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            peer: None,
            said: None,
        }
    }

    // SSH bootstrap (P2)
    /// Names the stream's peer `peer`, for logs and for telling SSH links apart.
    pub fn peer(mut self, peer: impl Into<String>) -> Self {
        self.peer = Some(peer.into());
        self
    }

    /// Sets `name` to `value` for the child.
    pub fn env(mut self, name: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    /// Keeps the child's stderr in `said` (logged at debug as it arrives) instead of passing it
    /// through.
    pub fn keep_said(mut self, said: Said) -> Self {
        self.said = Some(said);
        self
    }
}

impl Dialer for CommandDialer {
    async fn dial(&self) -> io::Result<Stream> {
        let mut command = tokio::process::Command::new(&self.program);
        command
            .args(&self.args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if self.said.is_some() {
                Stdio::piped()
            } else {
                Stdio::inherit()
            })
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout pipe"))?;
        if let (Some(said), Some(stderr)) = (&self.said, child.stderr.take()) {
            said.clear();
            let (said, peer) = (said.clone(), self.describe());
            // Read to the end, so the child never blocks on a full pipe.
            tokio::spawn(async move {
                let mut lines = tokio::io::BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(%peer, "{line}");
                    said.push(&line);
                }
            });
        }
        Ok(Stream::new(stdout, stdin, self.describe()).keep_alive(child))
    }

    fn describe(&self) -> String {
        if let Some(peer) = &self.peer {
            return peer.clone();
        }
        let mut out = self.program.to_string_lossy().into_owned();
        for arg in &self.args {
            out.push(' ');
            out.push_str(&arg.to_string_lossy());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn said_keeps_the_last_whole_lines_within_its_bound() {
        let said = Said::default();
        for n in 0..400 {
            said.push(&format!("line {n:03} {}", "x".repeat(20)));
        }
        let text = said.text();
        assert!(text.len() <= SAID, "{}", text.len());
        assert!(text.starts_with("line "), "only whole lines: {text:.40}");
        assert!(text.ends_with(&format!("line 399 {}", "x".repeat(20))));
        said.push(&"y".repeat(5000));
        assert!(said.text().len() <= SAID);
    }
}
