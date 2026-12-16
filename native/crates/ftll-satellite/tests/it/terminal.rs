//! Terminals through the real satellite server, on real PTYs running `/bin/sh`: output and
//! colours, resizing, detaching and attaching again with replay, the history's bounds, exits,
//! deleting a thread, and a runaway `yes` beside other traffic.
#![cfg(unix)]

use std::time::{Duration, Instant};

use ftll_link::Lane;
use ftll_protocol::terminal::{Decoder, Frame, Open, Size, Status, TerminalId, TerminalInfo};
use ftll_protocol::{Command, ErrorCode, Reply, Request, ThreadId};
use ftll_satellite::terminal::{Config, Shell};
use ftll_testkit::{Client, Daemon};

/// Long enough that only a real hang fails a wait, on a machine loaded by parallel builds.
const WAIT: Duration = Duration::from_secs(60);

struct Setup {
    daemon: Daemon,
    client: Client,
    thread: ThreadId,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

async fn setup() -> Setup {
    setup_with(Config::default()).await
}

async fn setup_with(config: Config) -> Setup {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    daemon.orchestrator.terminals.configure(Config {
        shell: Shell::Program(vec!["/bin/sh".into()]),
        ..config
    });
    let mut client = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("the project is added")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("the thread is created")
    };
    Setup {
        daemon,
        client,
        thread: thread.id,
        _dirs: (data, folder),
    }
}

fn id(name: &str) -> TerminalId {
    TerminalId::parse(name).unwrap()
}

/// One attach: the lane, and what came on it.
struct Attached {
    info: TerminalInfo,
    from: u64,
    reset: bool,
    lane: Lane,
    decoder: Decoder,
    /// Output bytes since the attach (after the last reset).
    output: Vec<u8>,
    /// The offset after the last output byte.
    offset: u64,
    /// Output bytes received in all, across resets.
    received: u64,
    frames: Vec<Frame>,
}

impl Attached {
    async fn write(&mut self, text: &str) {
        self.lane.send(text.as_bytes()).await.unwrap();
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    /// What a failed wait reports: the size of the output, and its end.
    fn tail(&self) -> String {
        let text = self.text();
        let start = text.len() - text.chars().rev().take(200).map(char::len_utf8).sum::<usize>();
        format!("{} bytes ending {:?}", self.output.len(), &text[start..])
    }

    /// Reads frames until `done` holds, or panics after [`WAIT`].
    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.lane.recv())
                .await
                .unwrap_or_else(|_| panic!("waiting for {what}; got {}", self.tail()));
            let Some(chunk) = chunk.unwrap() else {
                assert!(
                    done(self),
                    "the lane ended waiting for {what}; got {}",
                    self.tail()
                );
                return;
            };
            self.decoder.push(&chunk);
            while let Some(frame) = self.decoder.next_frame().unwrap() {
                match &frame {
                    Frame::Output(bytes) => {
                        self.output.extend_from_slice(bytes);
                        self.offset += bytes.len() as u64;
                        self.received += bytes.len() as u64;
                    }
                    Frame::Reset { from, .. } => {
                        self.output.clear();
                        self.offset = *from;
                    }
                    _ => {}
                }
                self.frames.push(frame);
            }
        }
    }

    async fn until_text(&mut self, needle: &str) {
        let needle = needle.to_owned();
        self.until(&needle.clone(), move |a| a.text().contains(&needle))
            .await;
    }
}

async fn attach(
    client: &mut Client,
    thread: &ThreadId,
    terminal: &TerminalId,
    size: Size,
    open: bool,
    after: Option<u64>,
) -> Result<Attached, ftll_protocol::RpcError> {
    let reply = client
        .request(Request::TerminalAttach {
            thread: thread.clone(),
            terminal: terminal.clone(),
            size,
            open: open.then(Open::default),
            after,
        })
        .await?;
    Ok(accept(client, reply).await)
}

async fn accept(client: &Client, reply: Reply) -> Attached {
    let Reply::TerminalAttached {
        terminal: info,
        ticket,
        from,
        reset,
    } = reply
    else {
        panic!("an attach answers with its lane: {reply:?}")
    };
    let lane = client.link().accept_lane(&ticket).await.unwrap();
    Attached {
        info,
        from,
        reset,
        lane,
        decoder: Decoder::default(),
        output: Vec::new(),
        offset: from,
        received: 0,
        frames: Vec::new(),
    }
}

const SIZE: Size = Size::new(80, 24);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shell_runs_in_the_threads_folder_and_echoes() {
    let mut s = setup().await;
    let term = id("term-1");
    let mut t = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    assert_eq!(t.info.label, "sh");
    assert_eq!(t.info.status, Status::Running);
    assert!(
        (t.from, t.reset) == (0, true),
        "a new terminal replays from its start"
    );
    t.write("echo hello-$((40+2)); pwd\n").await;
    t.until_text("hello-42").await;
    let cwd = std::fs::canonicalize(&t.info.cwd).unwrap();
    t.until_text(cwd.to_str().unwrap()).await;
    assert!(matches!(t.frames.first(), Some(Frame::Reset { from: 0, .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn colours_arrive_as_the_program_wrote_them() {
    let mut s = setup().await;
    let mut t = attach(&mut s.client, &s.thread, &id("colours"), SIZE, true, None)
        .await
        .unwrap();
    t.write("printf '\\033[31mred\\033[0m \\033[38;2;1;2;3mtrue\\033[0m\\n'\n")
        .await;
    t.until_text("\x1b[31mred\x1b[0m \x1b[38;2;1;2;3mtrue\x1b[0m")
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resize_reaches_the_pty_and_other_attaches() {
    let mut s = setup().await;
    let term = id("sized");
    let mut a = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    let mut other = Client::connect(s.daemon.addr).await;
    // Leave B's lane pending until after the resize. Its reply still says 80 by 24.
    let pending = other
        .request(Request::TerminalAttach {
            thread: s.thread.clone(),
            terminal: term.clone(),
            size: SIZE,
            open: None,
            after: None,
        })
        .await
        .unwrap();
    let reply = s
        .client
        .request(Request::TerminalResize {
            thread: s.thread.clone(),
            terminal: term.clone(),
            size: Size::new(100, 30),
        })
        .await;
    assert_eq!(reply, Ok(Reply::Accepted));
    let mut b = accept(&other, pending).await;
    assert_eq!(b.info.size, SIZE);
    a.write("stty size\n").await;
    a.until_text("30 100").await;
    b.until("the resize", |b| {
        b.frames.contains(&Frame::Resized(Size::new(100, 30)))
    })
    .await;
    let bad = s
        .client
        .request(Request::TerminalResize {
            thread: s.thread.clone(),
            terminal: term,
            size: Size::new(0, 30),
        })
        .await;
    assert_eq!(bad.unwrap_err().code, ErrorCode::BadRequest);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn detaching_keeps_the_terminal_and_attaching_again_replays() {
    let mut s = setup().await;
    let term = id("kept");
    let mut t = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    t.write("echo first-$((1+1))\n").await;
    t.until_text("first-2").await;
    // Output written while nobody is attached waits in the history.
    t.write("sleep 0.5; echo while-$((2+2))-away\n").await;
    let read_up_to = t.offset;
    drop(t);
    tokio::time::sleep(Duration::from_millis(1200)).await;

    // From a new link, as after a reconnect: only what was missed.
    let mut again = Client::connect(s.daemon.addr).await;
    let mut t = attach(&mut again, &s.thread, &term, SIZE, false, Some(read_up_to))
        .await
        .unwrap();
    assert!(
        !t.reset && t.from == read_up_to,
        "an attach resumes where it left off"
    );
    t.until_text("while-4-away").await;
    assert!(
        !t.text().contains("first-2"),
        "nothing it already had: {:?}",
        t.text()
    );

    // From scratch (a new window): a reset and everything kept.
    let mut fresh = attach(&mut again, &s.thread, &term, SIZE, false, None)
        .await
        .unwrap();
    assert!(fresh.reset);
    fresh.until_text("while-4-away").await;
    assert!(fresh.text().contains("first-2"));

    // An offset from before the history (or from another terminal) also replays everything.
    let mut odd = attach(&mut again, &s.thread, &term, SIZE, false, Some(u64::MAX))
        .await
        .unwrap();
    assert!(odd.reset);
    odd.until_text("first-2").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_history_keeps_the_newest_lines() {
    let mut s = setup_with(Config {
        history_lines: 500,
        ..Config::default()
    })
    .await;
    let term = id("long");
    let mut t = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    t.write("seq 1 3000; echo seq-done\n").await;
    t.until_text("\nseq-done").await;
    let mut late = Client::connect(s.daemon.addr).await;
    let mut replay = attach(&mut late, &s.thread, &term, SIZE, false, None)
        .await
        .unwrap();
    replay.until_text("\nseq-done").await;
    let text = replay.text();
    let Some(Frame::Reset { from, .. }) = replay.frames.first() else {
        panic!("a replay starts with a reset")
    };
    assert!(*from > 0, "the oldest output is gone");
    let lines = text.lines().count();
    assert!(lines <= 501, "{lines} lines kept");
    assert!(text.contains("\n3000\r\n") || text.contains("\n3000\n"));
    assert!(
        !text.contains("\n2000\r\n"),
        "line 2000 is older than the last 500"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_exit_is_reported_and_the_terminal_stays_listed() {
    let mut s = setup().await;
    let term = id("exits");
    let mut t = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    t.write("exit 3\n").await;
    t.until("the exit", |t| {
        t.frames.contains(&Frame::Exited { code: Some(3) })
    })
    .await;
    assert_eq!(t.lane.recv().await.unwrap(), None, "the satellite ends its side");
    let Ok(Reply::Terminals { terminals }) = s
        .client
        .request(Request::TerminalList {
            thread: s.thread.clone(),
        })
        .await
    else {
        panic!("a list")
    };
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].status, Status::Exited { code: Some(3) });
    // Closing it forgets it; closing again is fine.
    for _ in 0..2 {
        let closed = s
            .client
            .request(Request::TerminalClose {
                thread: s.thread.clone(),
                terminal: term.clone(),
            })
            .await;
        assert_eq!(closed, Ok(Reply::Accepted));
    }
    assert_eq!(s.daemon.orchestrator.terminals.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_are_checked() {
    let mut s = setup().await;
    let missing = attach(&mut s.client, &s.thread, &id("nope"), SIZE, false, None).await;
    assert_eq!(
        missing.err().unwrap().code,
        ErrorCode::NotFound,
        "attach without open"
    );
    let unknown = attach(&mut s.client, &"t-unknown".into(), &id("x"), SIZE, true, None).await;
    assert_eq!(
        unknown.err().unwrap().code,
        ErrorCode::NotFound,
        "an unknown thread"
    );
    let tiny = attach(&mut s.client, &s.thread, &id("x"), Size::new(0, 0), true, None).await;
    assert_eq!(tiny.err().unwrap().code, ErrorCode::BadRequest);
    let long = s
        .client
        .request(Request::TerminalAttach {
            thread: s.thread.clone(),
            terminal: id("x"),
            size: SIZE,
            open: Some(Open {
                command: Some("x".repeat(ftll_protocol::terminal::MAX_COMMAND + 1)),
            }),
            after: None,
        })
        .await;
    assert_eq!(long.unwrap_err().code, ErrorCode::BadRequest);
    // A thread may have so many.
    let mut lanes = Vec::new();
    for n in 0..ftll_protocol::terminal::MAX_PER_THREAD {
        lanes.push(
            attach(&mut s.client, &s.thread, &id(&format!("t{n}")), SIZE, true, None)
                .await
                .unwrap(),
        );
    }
    let over = attach(&mut s.client, &s.thread, &id("one-more"), SIZE, true, None).await;
    assert_eq!(over.err().unwrap().code, ErrorCode::Conflict);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_opens_of_one_id_start_one_terminal() {
    let s = setup().await;
    let term = id("twice");
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let (addr, thread, term) = (s.daemon.addr, s.thread.clone(), term.clone());
        tasks.push(tokio::spawn(async move {
            let mut client = Client::connect(addr).await;
            let t = attach(&mut client, &thread, &term, SIZE, true, None)
                .await
                .unwrap();
            (t.info.created_at, client, t)
        }));
    }
    let mut created = Vec::new();
    let mut keep = Vec::new();
    for task in tasks {
        let (at, client, t) = task.await.unwrap();
        created.push(at);
        keep.push((client, t));
    }
    created.dedup();
    assert_eq!(created.len(), 1, "every open found the same terminal");
    assert_eq!(s.daemon.orchestrator.terminals.count(), 1);
}

/// Whether process `pid` still exists (a zombie counts as gone: it has exited).
fn alive(pid: i32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

fn pids(text: &str, tag: &str) -> Vec<i32> {
    text.match_indices(tag)
        .filter_map(|(at, _)| {
            let rest = &text[at + tag.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_the_thread_stops_everything_its_terminals_started() {
    let mut s = setup().await;
    let mut t = attach(&mut s.client, &s.thread, &id("doomed"), SIZE, true, None)
        .await
        .unwrap();
    // The shell, a background job, and a foreground one.
    // `set +H` on a line of its own: an interactive bash reads `$!` as history before it runs.
    t.write("set +H 2>/dev/null\n").await;
    t.write("echo shell=$$; sleep 301 & echo job=$!; sh -c 'echo front=$$; exec sleep 302'\n")
        .await;
    t.until("three pids", |t| {
        let text = t.text();
        !pids(&text, "shell=").is_empty()
            && !pids(&text, "job=").is_empty()
            && !pids(&text, "front=").is_empty()
    })
    .await;
    let text = t.text();
    let all: Vec<i32> = ["shell=", "job=", "front="]
        .iter()
        .map(|tag| pids(&text, tag)[0])
        .collect();
    assert!(all.iter().all(|&pid| alive(pid)), "running: {all:?}");
    let deleted = s
        .client
        .command(Command::ThreadDelete {
            thread: s.thread.clone(),
        })
        .await;
    assert_eq!(deleted, Ok(Reply::Accepted));
    t.until("the close", |t| t.frames.contains(&Frame::Closed)).await;
    let deadline = Instant::now() + WAIT;
    while all.iter().any(|&pid| alive(pid)) {
        assert!(
            Instant::now() < deadline,
            "still running: {:?}",
            all.iter().filter(|&&p| alive(p)).collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(s.daemon.orchestrator.terminals.count(), 0);
    // And none starts for it again.
    let again = attach(&mut s.client, &s.thread, &id("doomed"), SIZE, true, None).await;
    assert_eq!(again.err().unwrap().code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_racing_the_threads_delete_leaves_nothing_running() {
    for round in 0..5 {
        let mut s = setup().await;
        let (addr, thread) = (s.daemon.addr, s.thread.clone());
        let open = tokio::spawn(async move {
            let mut client = Client::connect(addr).await;
            let attached = attach(&mut client, &thread, &id("racer"), SIZE, true, None).await;
            (client, attached.ok().map(|t| t.info))
        });
        if round % 2 == 0 {
            tokio::time::sleep(Duration::from_millis(5 * round)).await;
        }
        let deleted = s
            .client
            .command(Command::ThreadDelete {
                thread: s.thread.clone(),
            })
            .await;
        assert_eq!(deleted, Ok(Reply::Accepted));
        let _ = open.await.unwrap();
        assert_eq!(s.daemon.orchestrator.terminals.count(), 0, "round {round}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runaway_yes_holds_up_nothing_else() {
    let mut s = setup().await;
    let mut flood = attach(&mut s.client, &s.thread, &id("yes"), SIZE, true, None)
        .await
        .unwrap();
    flood.write("yes\n").await;
    // Read a little, then stop reading: the lane's credit runs out and the terminal keeps going
    // into its history. `yes` fills the 5,000-line history in 15 KB, so a reader that falls behind
    // gets a reset and the history again; what counts is everything received.
    flood.until("the flood", |t| t.received > 256 * 1024).await;
    let started = Instant::now();
    for _ in 0..50 {
        let listed = s.client.command(Command::ProjectList).await;
        assert!(matches!(listed, Ok(Reply::Projects { .. })));
    }
    let mut other = attach(&mut s.client, &s.thread, &id("calm"), SIZE, true, None)
        .await
        .unwrap();
    other.write("echo calm-$((3*3))\n").await;
    other.until_text("calm-9").await;
    // The budget is on the wall clock, so it holds in release only; in a debug build the steps
    // above still finish (each would wait out WAIT if the flood held it up).
    let took = started.elapsed();
    assert!(
        cfg!(debug_assertions) || took < Duration::from_secs(3),
        "commands and another terminal took {took:?}"
    );
    // The flood stops with Ctrl-C, and the stalled attach catches up from the history.
    flood.write("\x03echo stopped-$((5*5))\n").await;
    flood.until_text("stopped-25").await;
}

#[tokio::test]
async fn a_project_move_waits_for_the_terminal_and_the_next_shell_uses_the_new_folder() {
    let mut s = setup().await;
    let folder = tempfile::tempdir().unwrap();
    let target = crate::sidebar::add_project(&mut s.client, folder.path()).await;
    let term = id("term-move");
    let _first = attach(&mut s.client, &s.thread, &term, SIZE, true, None)
        .await
        .unwrap();
    let command = Command::ThreadMoveProject {
        model: None,
        thread: s.thread.clone(),
        project: target.id,
        machine: None,
    };
    let refusal = s.client.command(command.clone()).await.unwrap_err();
    assert_eq!(refusal.code, ErrorCode::Conflict);
    assert!(refusal.message.contains("terminals"));
    s.client
        .request(Request::TerminalClose {
            thread: s.thread.clone(),
            terminal: term.clone(),
        })
        .await
        .unwrap();
    let Reply::Thread { thread } = s.client.command(command).await.unwrap() else {
        panic!("move")
    };
    let next = attach(&mut s.client, &thread.id, &term, SIZE, true, None)
        .await
        .unwrap();
    assert_eq!(
        std::fs::canonicalize(next.info.cwd).unwrap(),
        folder.path().canonicalize().unwrap()
    );
}
