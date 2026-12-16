//! `ftll_terminal`: a thread's terminals, the same ones the app shows (unit M1).
//!
//! The commander attaches to the terminal on its machine the way the app's relay does
//! ([`crate::server`]'s terminals), but holds the lane itself: it reads the frames for a bounded
//! time, types `run`'s input, and detaches. The terminal keeps running on its satellite. Output is
//! returned as plain text (escape sequences stripped), the newest
//! [`TERMINAL_OUTPUT_MAX`](ftll_mcp::tools::fleet::TERMINAL_OUTPUT_MAX) bytes, with the offset to
//! `read` after next time.

use std::time::{Duration, Instant};

use ftll_link::LinkError;
use ftll_mcp::tools::fleet::{
    TERMINAL, TERMINAL_OUTPUT_MAX, TERMINAL_USAGE, TERMINAL_WAIT_MAX_MS, TERMINAL_WAIT_MS, TerminalAction,
};
use ftll_mcp::tools::parse;
use ftll_protocol::terminal::{Decoder, Frame, Open, Size, TerminalId};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RpcError, ThreadId};
use serde_json::{Value, json};

use super::access::Need;
use super::agent::{self, Act, AgentTool};
use super::{BoxFuture, Done};

/// The name a terminal gets when the agent gives none.
const DEFAULT: &str = "agent";
/// How long a terminal request waits for its machine.
const ASK: Duration = Duration::from_secs(30);
/// Output that stops for this long is taken as done, once some came.
const QUIET: Duration = Duration::from_millis(400);
/// The size agents' terminals get.
const SIZE: Size = Size::new(120, 40);

pub struct TerminalTool;

impl AgentTool for TerminalTool {
    fn name(&self) -> &'static str {
        TERMINAL
    }

    fn run<'a>(&'a self, act: &'a Act, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let action = match parse::<TerminalAction>(&arguments, TERMINAL_USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            match action {
                TerminalAction::List { thread } => list(act, thread).await,
                TerminalAction::Open {
                    thread,
                    terminal,
                    command,
                    wait_ms,
                } => attach(act, thread, terminal, Some(Open { command }), None, None, wait_ms).await,
                TerminalAction::Run {
                    thread,
                    terminal,
                    input,
                    wait_ms,
                } => {
                    let mut input = input;
                    input.push('\r');
                    attach(
                        act,
                        thread,
                        terminal,
                        Some(Open::default()),
                        None,
                        Some(input),
                        wait_ms,
                    )
                    .await
                }
                TerminalAction::Read {
                    thread,
                    terminal,
                    after,
                    wait_ms,
                } => attach(act, thread, terminal, None, after, None, wait_ms).await,
                TerminalAction::Close { thread, terminal } => close(act, thread, terminal).await,
            }
        })
    }
}

fn terminal_id(name: Option<String>) -> Result<TerminalId, ToolResult> {
    let name = name.unwrap_or_else(|| DEFAULT.into());
    TerminalId::parse(&name)
        .ok_or_else(|| ToolResult::error("A terminal's name is 1 to 128 letters, digits, `.`, `_` or `-`."))
}

/// `request` to the machine `thread` lives on.
async fn ask(
    act: &Act,
    thread: &ThreadId,
    request: Request,
    step: &str,
) -> Result<(ftll_link::Link, Reply), ToolResult> {
    let wanted = thread.clone();
    let machine = act
        .commander
        .read(move |core| core.thread_machine(&wanted))
        .await
        .map_err(agent::refused)?;
    let Some(linked) = act.commander.linked(&machine).filter(|l| !l.link.is_closed()) else {
        return Err(agent::refused(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} is offline."),
        )));
    };
    let payload = ftll_link::Payload::json(&ClientRequest::new(act.derived(step), request))
        .map_err(|error| ToolResult::error(format!("FTLL's construct failed: {error}")))?;
    match linked.link.request_raw(payload, ASK).await {
        Ok(reply) => reply
            .decode::<Reply>()
            .map(|reply| (linked.link.clone(), reply))
            .map_err(|error| ToolResult::error(format!("FTLL's construct failed: {error}"))),
        Err(LinkError::Remote(error)) => Err(agent::refused(error)),
        Err(error) => Err(agent::refused(RpcError::new(
            ErrorCode::Unreachable,
            format!("the machine's link failed: {error}"),
        ))),
    }
}

async fn list(act: &Act, thread: ThreadId) -> Done {
    if let Err(result) = super::thread::reach(act, &thread, Need::Read).await {
        return result.into();
    }
    match ask(
        act,
        &thread,
        Request::TerminalList {
            thread: thread.clone(),
        },
        "list",
    )
    .await
    {
        Ok((_, Reply::Terminals { terminals })) => {
            ToolResult::json(&json!({ "terminals": terminals })).into()
        }
        Ok((_, other)) => {
            ToolResult::error(format!("FTLL's construct failed: the machine answered {other:?}")).into()
        }
        Err(result) => result.into(),
    }
}

async fn close(act: &Act, thread: ThreadId, terminal: Option<String>) -> Done {
    if let Err(result) = super::thread::reach(act, &thread, Need::Operate).await {
        return result.into();
    }
    let terminal = match terminal_id(terminal) {
        Ok(terminal) => terminal,
        Err(result) => return result.into(),
    };
    let request = Request::TerminalClose {
        thread: thread.clone(),
        terminal: terminal.clone(),
    };
    match ask(act, &thread, request, "close").await {
        Ok(_) => Done::kept(ToolResult::json(
            &json!({ "terminal": terminal, "status": "closed" }),
        )),
        Err(result) => result.into(),
    }
}

async fn attach(
    act: &Act,
    thread: ThreadId,
    terminal: Option<String>,
    open: Option<Open>,
    after: Option<u64>,
    input: Option<String>,
    wait_ms: Option<u64>,
) -> Done {
    // Watching is reading; starting one or typing is acting.
    let need = if open.is_some() || input.is_some() {
        Need::Operate
    } else {
        Need::Read
    };
    if let Err(result) = super::thread::reach(act, &thread, need).await {
        return result.into();
    }
    let terminal = match terminal_id(terminal) {
        Ok(terminal) => terminal,
        Err(result) => return result.into(),
    };
    let wait = Duration::from_millis(wait_ms.unwrap_or(TERMINAL_WAIT_MS).min(TERMINAL_WAIT_MAX_MS));
    let request = Request::TerminalAttach {
        thread: thread.clone(),
        terminal: terminal.clone(),
        size: SIZE,
        open,
        after,
    };
    let (link, reply) = match ask(act, &thread, request, "attach").await {
        Ok(answered) => answered,
        Err(result) => return result.into(),
    };
    let Reply::TerminalAttached {
        terminal: info,
        ticket,
        from,
        ..
    } = reply
    else {
        return ToolResult::error(
            "FTLL's construct failed: the machine answered an attach with something else.",
        )
        .into();
    };
    let lane = match link.accept_lane(&ticket).await {
        Ok(lane) => lane,
        Err(error) => return ToolResult::error(format!("FTLL's construct failed: {error}")).into(),
    };
    let (mut tx, mut rx) = lane.split();
    let mut screen = Screen::new(from);
    let mut decoder = Decoder::default();
    // What is there already, before typing: read until it goes quiet.
    if input.is_some() {
        let settle = Instant::now() + Duration::from_secs(2);
        drain(
            &mut rx,
            &mut decoder,
            &mut screen,
            settle,
            Duration::from_millis(150),
        )
        .await;
        screen.text.clear();
    }
    if let Some(input) = &input
        && let Err(error) = tx.send(input.as_bytes()).await
    {
        return ToolResult::error(format!("FTLL could not type into the terminal: {error}")).into();
    }
    let deadline = Instant::now() + wait;
    drain(&mut rx, &mut decoder, &mut screen, deadline, QUIET).await;
    let output = screen.plain();
    let result = ToolResult::json(&json!({
        "terminal": info.id,
        "label": info.label,
        "status": screen.exited.map(|code| json!({ "exited": code })).unwrap_or(json!("running")),
        "offset": screen.offset,
        "output": output,
    }));
    if input.is_some() {
        Done::kept(result)
    } else {
        Done::fresh(result)
    }
}

/// What came out of a terminal while attached.
struct Screen {
    /// The offset after the last output byte seen.
    offset: u64,
    text: Vec<u8>,
    exited: Option<Option<i32>>,
}

impl Screen {
    fn new(from: u64) -> Self {
        Self {
            offset: from,
            text: Vec::new(),
            exited: None,
        }
    }

    fn take(&mut self, frame: Frame) {
        match frame {
            Frame::Output(bytes) => {
                self.offset += bytes.len() as u64;
                self.text.extend_from_slice(&bytes);
            }
            Frame::Reset { from, .. } => {
                self.offset = from;
                self.text.clear();
            }
            Frame::Exited { code } => self.exited = Some(code),
            Frame::Resized(_) | Frame::Closed => {}
        }
        if self.text.len() > TERMINAL_OUTPUT_MAX * 2 {
            let cut = self.text.len() - TERMINAL_OUTPUT_MAX;
            self.text.drain(..cut);
        }
    }

    fn plain(&self) -> String {
        let text = plain(&self.text);
        if text.len() <= TERMINAL_OUTPUT_MAX {
            return text;
        }
        let mut start = text.len() - TERMINAL_OUTPUT_MAX;
        while !text.is_char_boundary(start) {
            start += 1;
        }
        format!("… {}", &text[start..])
    }
}

/// Reads frames until `deadline`, or until output has been quiet for `quiet` after some came.
async fn drain(
    rx: &mut ftll_link::LaneReceiver,
    decoder: &mut Decoder,
    screen: &mut Screen,
    deadline: Instant,
    quiet: Duration,
) {
    let mut seen = false;
    loop {
        let until = if seen {
            deadline.min(Instant::now() + quiet)
        } else {
            deadline
        };
        match tokio::time::timeout_at(until.into(), rx.recv()).await {
            Ok(Ok(Some(chunk))) => {
                decoder.push(&chunk);
                while let Ok(Some(frame)) = decoder.next_frame() {
                    let closed = matches!(frame, Frame::Closed | Frame::Exited { .. });
                    screen.take(frame);
                    if closed {
                        return;
                    }
                }
                seen = true;
            }
            _ => return,
        }
    }
}

/// Terminal output as text: escape sequences dropped, carriage returns folded.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters, then one final byte in @..~.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => out.push('\n'),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_reads_as_plain_text() {
        let raw = b"\x1b[1;32m$\x1b[0m echo hi\r\nhi\r\n\x1b]0;title\x07done\x08";
        assert_eq!(plain(raw), "$ echo hi\nhi\ndone");
        let mut screen = Screen::new(10);
        screen.take(Frame::Output(b"abc".to_vec()));
        assert_eq!(screen.offset, 13);
        screen.take(Frame::Reset {
            from: 2,
            preamble: Vec::new(),
        });
        assert_eq!((screen.offset, screen.text.len()), (2, 0));
    }
}
