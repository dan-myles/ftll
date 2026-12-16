//! The Terminal tab through Rune's runtime, with an outbox whose terminals the test plays: the
//! Terminal tab opening one, typing reaching it, resizes, selection and copy, tabs, splits and
//! the keys that make them, the panel toggle, and a closed terminal's pane going.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_client::{
    Outbox, TerminalEvent, TerminalEvents, TerminalHandle, TerminalList, TerminalOp, TerminalSpec,
};
use ftll_protocol::terminal::{Size, Status as Remote, TerminalId, TerminalInfo};
use ftll_protocol::{Command, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use tokio::sync::mpsc;

use super::emulator::Status;
use crate::app::State;
use crate::git::Tab;

/// One terminal the app attached: what it asked for, its ops, and where its output goes.
struct Attached {
    spec: TerminalSpec,
    ops: mpsc::UnboundedReceiver<TerminalOp>,
    events: mpsc::Sender<TerminalEvent>,
}

#[derive(Default)]
struct Machine {
    attached: Mutex<Vec<Attached>>,
    listed: Mutex<Vec<TerminalInfo>>,
}

impl Outbox for Machine {
    fn send(&self, _: Command) -> RequestId {
        RequestId("r".into())
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
    fn terminal(&self, spec: TerminalSpec) -> Option<(TerminalHandle, TerminalEvents)> {
        let (handle, ops) = TerminalHandle::channel();
        let (events, rx) = mpsc::channel(64);
        self.attached.lock().unwrap().push(Attached { spec, ops, events });
        Some((handle, rx))
    }
    fn terminals(&self, _: ThreadId) -> Option<TerminalList> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = tx.send(Ok(self.listed.lock().unwrap().clone()));
        Some(rx)
    }
}

impl Machine {
    fn count(&self) -> usize {
        self.attached.lock().unwrap().len()
    }

    fn send(&self, index: usize, event: TerminalEvent) {
        let events = self.attached.lock().unwrap()[index].events.clone();
        events.try_send(event).unwrap();
    }

    fn info(&self, index: usize) -> TerminalInfo {
        let spec = self.attached.lock().unwrap()[index].spec.clone();
        TerminalInfo {
            thread: spec.thread,
            id: spec.id,
            label: "zsh".into(),
            cwd: "/src/ftll".into(),
            size: spec.size,
            status: Remote::Running,
            command: None,
            created_at: 0,
        }
    }

    /// Everything the app sent terminal `index` so far.
    fn ops(&self, index: usize) -> Vec<TerminalOp> {
        let mut attached = self.attached.lock().unwrap();
        let mut out = Vec::new();
        while let Ok(op) = attached[index].ops.try_recv() {
            out.push(op);
        }
        out
    }

    fn written(&self, index: usize) -> Vec<u8> {
        self.ops(index)
            .into_iter()
            .filter_map(|op| match op {
                TerminalOp::Write(bytes) => Some(bytes),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Machine>) {
    let machine = Arc::new(Machine::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(machine.clone());
    state
        .terminal
        .set_waker(Arc::new(|| WOKEN.with_wake(|n| *n += 1)));
    let mut rt = Runtime::new(
        state,
        crate::view,
        (1180.0, 760.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.poll = Some(crate::app::poll);
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    (rt, machine)
}

fn frames(rt: &mut Runtime<State>, n: usize) {
    for _ in 0..n {
        rt.frame(1.0 / 60.0);
    }
}

/// Every parse thread's wakes, as the app's waker would see them: a count and a signal.
struct Wakes {
    count: Mutex<u64>,
    signal: std::sync::Condvar,
}

impl Wakes {
    fn with_wake(&self, f: impl FnOnce(&mut u64)) {
        f(&mut self.count.lock().unwrap());
        self.signal.notify_all();
    }
}

static WOKEN: Wakes = Wakes {
    count: Mutex::new(0),
    signal: std::sync::Condvar::new(),
};

/// Runs frames until `done`. Between frames it waits for a parse thread to wake the app, as the
/// app does, so a loaded machine only makes it slower: only a real hang reaches the 60 s limit.
fn until(rt: &mut Runtime<State>, what: &str, done: impl Fn(&Runtime<State>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let seen = *WOKEN.count.lock().unwrap();
        rt.frame(1.0 / 60.0);
        if done(rt) {
            return;
        }
        assert!(Instant::now() < deadline, "waiting for {what}");
        // A wake since the count was read ends the wait at once, so none is missed. Tests share
        // the count, so another test's wake just means one more look; and a condition no parse
        // thread signals (a listing answered in a frame) gets its next look within a slice.
        let count = WOKEN.count.lock().unwrap();
        let slice = Duration::from_millis(10);
        drop(
            WOKEN
                .signal
                .wait_timeout_while(count, slice, |n| *n == seen)
                .unwrap(),
        );
    }
}

fn thread(rt: &Runtime<State>) -> ThreadId {
    rt.state.selected.clone().unwrap()
}

fn panes(rt: &Runtime<State>) -> Vec<super::PaneId> {
    let group = &rt.state.terminal.threads[&thread(rt)];
    group.tab().map(|t| t.panes()).unwrap_or_default()
}

fn screen_text(rt: &Runtime<State>, pane: super::PaneId) -> String {
    let pane = rt.state.terminal.pane(pane).unwrap();
    pane.session
        .screen
        .rows
        .iter()
        .map(|row| {
            let mut line = String::new();
            for run in &row.runs {
                while line.chars().count() < run.col as usize {
                    line.push(' ');
                }
                line.push_str(&run.text);
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn typed(rt: &mut Runtime<State>, text: &str) {
    for c in text.chars() {
        key(rt, Key::Text(c.to_string()), Mods::default());
    }
}

// Rune reports Ctrl as both the primary modifier and the physical Control key off macOS.
const MAC: bool = cfg!(target_os = "macos");
const PRIMARY: Mods = Mods {
    shift: false,
    cmd: true,
    alt: false,
    ctrl: !MAC,
    logo: MAC,
};
const TERMINAL: Mods = Mods {
    shift: !MAC,
    ..PRIMARY
};
const CYCLE: Mods = Mods {
    shift: MAC,
    alt: !MAC,
    ..PRIMARY
};

/// The Terminal tab showing, its first terminal attached and running.
fn shown() -> (Runtime<State>, Arc<Machine>) {
    shown_in(crate::scenes::streaming)
}

/// As [`shown`], over `scene`'s thread.
fn shown_in(scene: fn(&mut State)) -> (Runtime<State>, Arc<Machine>) {
    let (mut rt, machine) = runtime(scene);
    key(&mut rt, Key::Command('j'), PRIMARY);
    assert!(
        rt.state.git.open && rt.state.git.tab == Tab::Terminal,
        "The shortcut shows the terminal"
    );
    until(&mut rt, "a terminal to open", |_| machine.count() == 1);
    let info = machine.info(0);
    machine.send(0, TerminalEvent::Attached(info));
    machine.send(0, TerminalEvent::Reset { preamble: vec![] });
    machine.send(0, TerminalEvent::Output(b"\x1b[32m~/src/ftll\x1b[0m $ ".to_vec()));
    let pane = panes(&rt)[0];
    until(&mut rt, "the prompt", |rt| {
        screen_text(rt, pane).contains("~/src/ftll $")
    });
    (rt, machine)
}

#[test]
fn the_terminal_tab_opens_a_terminal_and_typing_reaches_it() {
    let (mut rt, machine) = shown();
    let spec = machine.attached.lock().unwrap()[0].spec.clone();
    assert!(spec.open.is_some(), "none were listed, so a new one starts");
    assert_eq!(spec.id.as_str(), "term-1");
    let pane = panes(&rt)[0];
    assert_eq!(
        rt.elements()
            .iter()
            .find(|e| e.focused)
            .and_then(|e| e.key.clone()),
        Some(super::pane_key(pane)),
        "the pane has focus"
    );
    machine.ops(0);
    typed(&mut rt, "ls");
    key(&mut rt, Key::Enter, Mods::default());
    key(&mut rt, Key::Up, Mods::default());
    key(
        &mut rt,
        if MAC {
            Key::Text("c".into())
        } else {
            Key::Command('c')
        },
        Mods {
            ctrl: true,
            cmd: !MAC,
            ..Mods::default()
        },
    );
    assert_eq!(machine.written(0), b"ls\r\x1b[A\x03");
    // Output comes back and draws.
    machine.send(
        0,
        TerminalEvent::Output(b"\r\nCargo.toml  README.md\r\n".to_vec()),
    );
    until(&mut rt, "the output", |rt| {
        screen_text(rt, pane).contains("Cargo.toml")
    });
}

#[test]
fn the_pty_follows_the_panes_size() {
    let (mut rt, machine) = shown();
    frames(&mut rt, 5);
    let pane = panes(&rt)[0];
    let size = rt.state.terminal.pane(pane).unwrap().session.screen.size;
    assert!(size.cols > 20 && size.rows > 20, "sized from the panel: {size:?}");
    let resized: Vec<Size> = machine
        .ops(0)
        .into_iter()
        .filter_map(|op| match op {
            TerminalOp::Resize(size) => Some(size),
            _ => None,
        })
        .collect();
    assert_eq!(
        resized.last(),
        Some(&size),
        "the machine hears the size the pane has"
    );
    // A wider window docks the panel wider: the terminal follows.
    rt.set_viewport((1600.0, 900.0), 2.0);
    frames(&mut rt, 5);
    let wider = rt.state.terminal.pane(pane).unwrap().session.screen.size;
    assert!(
        wider.cols > size.cols && wider.rows > size.rows,
        "{size:?} to {wider:?}"
    );
    assert!(machine.ops(0).contains(&TerminalOp::Resize(wider)));
}

#[test]
fn the_copy_shortcut_copies_the_dragged_selection() {
    let (mut rt, machine) = shown();
    machine.send(0, TerminalEvent::Output(b"\r\nhello world\r\n".to_vec()));
    let pane = panes(&rt)[0];
    until(&mut rt, "the text", |rt| {
        screen_text(rt, pane).contains("hello world")
    });
    let grid = rt.presented(&super::pane_key(pane)).unwrap().0;
    let (cw, ch) = ftll_design::theme::terminal::cell(&ftll_design::theme::Theme::new(true));
    let y = grid[1] + 1.5 * ch;
    rt.pointer_move(grid[0] + 0.2 * cw, y);
    rt.pointer_down(grid[0] + 0.2 * cw, y);
    rt.pointer_move(grid[0] + 2.0 * cw, y);
    rt.pointer_move(grid[0] + 4.8 * cw, y);
    rt.pointer_up(grid[0] + 4.8 * cw, y);
    frames(&mut rt, 2);
    assert_eq!(
        rt.state.terminal.pane(pane).unwrap().session.screen.selection,
        vec![(1, 0, 4)]
    );
    key(&mut rt, Key::Command('c'), TERMINAL);
    let copied = rt.take_copy_request().expect("a copy");
    assert_eq!(copied.content().text(), "hello");
    // Context chips (U6): the selection goes along with the next message as a chip.
    rt.state.composer.set_draft("Why does this say hello?");
    rt.frame(1.0 / 60.0);
    rt.click("terminal-excerpt");
    frames(&mut rt, 2);
    assert_eq!(rt.state.composer.draft.text, "Why does this say hello?");
    let chip = rt.state.composer.contexts[0].id;
    assert_eq!(rt.state.composer.contexts[0].text, "hello");
    assert!(rt.find(&format!("context-{chip}")).is_some());
    assert!(
        rt.find("terminal-excerpt").is_none(),
        "the selection went with it"
    );
    let pane_state = rt.state.terminal.pane_mut(pane).unwrap();
    pane_state.session.with(|e| e.select(1, 0, false, 2));
    // Reopen the panel to focus the terminal.
    key(&mut rt, Key::Command('j'), PRIMARY);
    key(&mut rt, Key::Command('j'), PRIMARY);
    frames(&mut rt, 1);
    // Typing clears the selection.
    typed(&mut rt, "x");
    assert!(
        rt.state
            .terminal
            .pane(pane)
            .unwrap()
            .session
            .screen
            .selection
            .is_empty()
    );
}

#[test]
fn tabs_and_splits_have_their_keys() {
    let (mut rt, machine) = shown();
    let below = if MAC {
        "Split below, ⇧⌘D"
    } else {
        "Split below, Ctrl+Shift+E"
    };
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("terminal-split-down") && e.label.as_deref() == Some(below))
    );
    // Split beside, then below.
    key(&mut rt, Key::Command('d'), TERMINAL);
    key(
        &mut rt,
        Key::Command(if MAC { 'd' } else { 'e' }),
        Mods {
            shift: true,
            ..PRIMARY
        },
    );
    assert_eq!(machine.count(), 3);
    assert_eq!(panes(&rt).len(), 3);
    let tab = rt.state.terminal.threads[&thread(&rt)].tab().unwrap().clone();
    let super::Node::Split { dir, second, .. } = &tab.root else {
        panic!("a split")
    };
    assert_eq!(*dir, super::Dir::Across);
    assert!(matches!(
        **second,
        super::Node::Split {
            dir: super::Dir::Down,
            ..
        }
    ));
    let ids: Vec<String> = machine
        .attached
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.spec.id.to_string())
        .collect();
    assert_eq!(ids, ["term-1", "term-2", "term-3"]);
    // Open a tab, then cycle both ways.
    key(&mut rt, Key::Command('t'), TERMINAL);
    let group = |rt: &Runtime<State>| {
        let g = &rt.state.terminal.threads[&thread(rt)];
        (
            g.tabs.len(),
            g.tabs.iter().position(|t| Some(t.id) == g.active).unwrap(),
        )
    };
    assert_eq!(group(&rt), (2, 1));
    key(&mut rt, Key::Command('['), CYCLE);
    assert_eq!(group(&rt), (2, 0));
    key(&mut rt, Key::Command(']'), CYCLE);
    assert_eq!(group(&rt), (2, 1));
    // The tab strip's tabs switch too.
    rt.click(&format!("terminal-tab-{}", tab.id.0));
    frames(&mut rt, 2);
    assert_eq!(group(&rt).1, 0);
    // Closing the focused pane stops its terminal on the machine.
    let focused = rt.state.terminal.threads[&thread(&rt)].tab().unwrap().focus;
    let index = machine
        .attached
        .lock()
        .unwrap()
        .iter()
        .position(|a| a.spec.id == rt.state.terminal.pane(focused).unwrap().terminal)
        .unwrap();
    rt.state.terminal.pane(focused).unwrap();
    rt.frame(1.0 / 60.0);
    rt.state.terminal_focus(focused);
    key(&mut rt, Key::Command('w'), TERMINAL);
    assert!(machine.ops(index).contains(&TerminalOp::Close));
    assert_eq!(panes(&rt).len(), 2);
}

#[test]
fn a_remote_close_keeps_the_selected_terminal_and_its_keyboard_focus() {
    let (mut rt, machine) = shown();
    key(&mut rt, Key::Command('t'), TERMINAL);
    let middle = panes(&rt)[0];
    key(&mut rt, Key::Command('t'), TERMINAL);
    let key = format!("terminal-tab-{}", middle.0);
    rt.click(&key);
    frames(&mut rt, 45);
    assert_eq!(panes(&rt), [middle]);
    let start = rt.presented(&key).unwrap().0[0];
    machine.send(0, TerminalEvent::Closed);
    until(&mut rt, "the earlier tab to close", |rt| {
        rt.state.terminal.threads[&thread(rt)].tabs.len() == 2
    });
    assert_eq!(panes(&rt), [middle]);
    typed(&mut rt, "x");
    assert_eq!(machine.written(1), b"x");
    assert!(machine.written(2).is_empty());
    let moving = rt.presented(&key).unwrap().0[0];
    frames(&mut rt, 45);
    let end = rt.presented(&key).unwrap().0[0];
    assert!(
        end < moving && moving < start,
        "tab jumped: {start} → {moving} → {end}"
    );
}

#[test]
fn the_buttons_open_and_split() {
    let (mut rt, machine) = shown();
    rt.click("terminal-split-down");
    until(&mut rt, "a second terminal to open", |_| machine.count() == 2);
    machine.send(1, TerminalEvent::Attached(machine.info(1)));
    machine.send(1, TerminalEvent::Reset { preamble: vec![] });
    machine.send(1, TerminalEvent::Output(b"ready".to_vec()));
    let pane = panes(&rt)[1];
    until(&mut rt, "the second prompt", |rt| {
        screen_text(rt, pane).contains("ready")
    });
    frames(&mut rt, 5);
    let first = rt.presented("terminal-box-1").unwrap().0;
    let second = rt.presented("terminal-box-2").unwrap().0;
    assert!(second[1] > first[1] + first[3]);
    assert!((first[3] - second[3]).abs() <= 1.);
    rt.click("terminal-maximize-2");
    until(&mut rt, "the first pane to exit", |rt| {
        rt.presented("terminal-box-1").is_none()
    });
    assert!(rt.presented("terminal-box-2").unwrap().0[3] > second[3]);
    typed(&mut rt, "x");
    rt.click("terminal-maximize-2");
    until(&mut rt, "the restored split", |rt| {
        rt.presented("terminal-box-1").is_some() && rt.presented_focus_key() == Some("terminal-pane-2")
    });
    typed(&mut rt, "y");
    assert_eq!(machine.written(1), b"xy");
    assert!(machine.written(0).is_empty());
    rt.click("terminal-close-2");
    frames(&mut rt, 2);
    assert!(machine.ops(1).contains(&TerminalOp::Close));
    rt.click("terminal-split");
    frames(&mut rt, 2);
    assert_eq!(panes(&rt).len(), 2);
    rt.click("terminal-new");
    frames(&mut rt, 2);
    assert_eq!(rt.state.terminal.threads[&thread(&rt)].tabs.len(), 2);
    assert_eq!(machine.count(), 4);
}

#[test]
fn showing_a_script_keeps_input_when_the_other_terminals_arrive() {
    let (mut rt, machine) = runtime(crate::composer::scenes::idle);
    let script = TerminalId::parse("script-dev").unwrap();
    rt.update(|s, tx| s.show_script(&script, tx));
    rt.update(|s, tx| s.show_script(&script, tx));
    assert_eq!(machine.count(), 1, "a second Show before listing reuses the pane");
    let mut other = machine.info(0);
    other.id = TerminalId::parse("term-2").unwrap();
    *machine.listed.lock().unwrap() = vec![machine.info(0), other];
    until(&mut rt, "the terminal list", |_| machine.count() == 2);
    typed(&mut rt, "x");
    assert_eq!(machine.written(1), b"", "the list stole the keystroke");
    assert_eq!(machine.written(0), b"x");

    // A background script adds a tab. Only Show switches to it.
    let next = TerminalId::parse("script-test").unwrap();
    let thread = thread(&rt);
    rt.update(|s, _| s.terminal_adopt(&thread, &next));
    frames(&mut rt, 2);
    typed(&mut rt, "y");
    assert_eq!(machine.written(0), b"y");
    rt.update(move |s, tx| s.show_script(&next, tx));
    frames(&mut rt, 2);
    typed(&mut rt, "z");
    assert_eq!(machine.count(), 3);
    assert_eq!(machine.written(2), b"z");
}

#[test]
fn listed_terminals_are_attached_not_started() {
    let (mut rt, machine) = runtime(crate::scenes::streaming);
    let thread = thread(&rt);
    *machine.listed.lock().unwrap() = vec![TerminalInfo {
        thread: thread.clone(),
        id: TerminalId::parse("term-4").unwrap(),
        label: "npm run dev".into(),
        cwd: "/src".into(),
        size: Size::new(80, 24),
        status: Remote::Running,
        command: Some("npm run dev".into()),
        created_at: 1,
    }];
    key(&mut rt, Key::Command('j'), PRIMARY);
    until(&mut rt, "the attach", |_| machine.count() == 1);
    let spec = machine.attached.lock().unwrap()[0].spec.clone();
    assert_eq!(spec.id.as_str(), "term-4");
    assert!(spec.open.is_none(), "an attach, not a start");
    // A new one after it takes the next free id.
    key(&mut rt, Key::Command('j'), PRIMARY);
    key(&mut rt, Key::Command('j'), PRIMARY);
    let pane = panes(&rt)[0];
    rt.state.terminal_focus(pane);
    key(&mut rt, Key::Command('t'), TERMINAL);
    let attached = machine.attached.lock().unwrap();
    assert_eq!(attached.len(), 2);
    assert_eq!(attached[1].spec.id.as_str(), "term-5");
    assert!(attached[1].spec.open.is_some(), "the new tab starts a terminal");
}

#[test]
fn an_exit_shows_and_a_close_takes_the_pane_away() {
    let (mut rt, machine) = shown();
    let pane = panes(&rt)[0];
    machine.send(0, TerminalEvent::Exited { code: Some(2) });
    until(&mut rt, "the exit", |rt| {
        rt.state.terminal.pane(pane).unwrap().session.screen.status == Status::Exited(Some(2))
    });
    frames(&mut rt, 1);
    assert!(rt.find(&format!("terminal-status-{}", pane.0)).is_some());
    rt.click(&format!("terminal-dismiss-{}", pane.0));
    frames(&mut rt, 2);
    assert!(panes(&rt).is_empty());
    assert!(
        rt.find("terminal-start").is_some(),
        "the empty state offers a new one"
    );
    // A terminal closed from elsewhere (its thread deleted) leaves on its own.
    rt.click("terminal-start");
    frames(&mut rt, 2);
    assert_eq!(machine.count(), 2);
    machine.send(1, TerminalEvent::Closed);
    until(&mut rt, "the close", |rt| panes(rt).is_empty());
}

#[test]
fn the_shortcut_hides_it_again_and_an_idle_terminal_draws_nothing() {
    let (mut rt, machine) = shown();
    frames(&mut rt, 10);
    let rested = rt.state.terminal.changes;
    // (The streaming scene's own thinking dither still steps; the terminal adds nothing.)
    frames(&mut rt, 60);
    assert_eq!(
        rt.state.terminal.changes, rested,
        "an idle terminal asks for no frame"
    );
    // Counted where the terminal polls, so a change the app's own poll takes is seen too.
    machine.send(0, TerminalEvent::Output(b"x".to_vec()));
    until(&mut rt, "output to wake it", |rt| {
        rt.state.terminal.changes > rested
    });
    key(&mut rt, Key::Command('j'), PRIMARY);
    assert!(!rt.state.git.open, "The shortcut hides the panel");
}

/// Frame times while `produce` feeds terminal 0 from another thread, as the connection would,
/// until `done` holds. Frames come every 4 ms, as at 240 Hz.
fn timed(
    rt: &mut Runtime<State>,
    machine: &Arc<Machine>,
    produce: impl FnOnce(mpsc::Sender<TerminalEvent>) + Send + 'static,
    done: impl Fn(&Runtime<State>) -> bool,
) -> Vec<f64> {
    let events = machine.attached.lock().unwrap()[0].events.clone();
    let producer = std::thread::spawn(move || produce(events));
    let mut times = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !(producer.is_finished() && done(rt)) {
        assert!(Instant::now() < deadline, "the output is drawn in time");
        let started = Instant::now();
        rt.frame(1.0 / 240.0);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
        std::thread::sleep(Duration::from_millis(4));
    }
    producer.join().unwrap();
    times
}

fn report(label: &str, times: &mut [f64]) -> f64 {
    times.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f64| times[((times.len() - 1) as f64 * p).round() as usize];
    println!(
        "{label}: {} frames, p50 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
        times.len(),
        at(0.5),
        at(0.99),
        times[times.len() - 1]
    );
    at(0.99)
}

/// A `cat` of 50,000 lines, then 300 full-screen redraws as `top` makes, over `scene`'s thread,
/// with each one's whole-app frame p99, and no frames from the terminal once it rests.
fn budget(scene: fn(&mut State), label: &str) -> (f64, f64) {
    let (mut rt, machine) = shown_in(scene);
    frames(&mut rt, 5);
    let pane = panes(&rt)[0];
    let rows = rt.state.terminal.pane(pane).unwrap().session.screen.size.rows as usize;

    let mut cat = timed(
        &mut rt,
        &machine,
        |events| {
            let mut chunk = Vec::with_capacity(64 * 1024);
            for i in 1..=50_000 {
                chunk.extend_from_slice(
                    format!("{i:>6}  fn handle(&mut self, event: Event) -> Result<()> {{\r\n").as_bytes(),
                );
                // About what a link brings: 64 KB every 2 ms, 32 MB/s.
                if chunk.len() >= 60 * 1024 {
                    events
                        .blocking_send(TerminalEvent::Output(std::mem::take(&mut chunk)))
                        .unwrap();
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            events.blocking_send(TerminalEvent::Output(chunk)).unwrap();
        },
        |rt| screen_text(rt, pane).contains(" 50000  fn handle"),
    );
    let cat_p99 = report(&format!("{label}: cat of 50,000 lines"), &mut cat);

    let mut top = timed(
        &mut rt,
        &machine,
        move |events| {
            for frame in 0..300 {
                let mut screen =
                    String::from("\x1b[H\x1b[2J\x1b[7m  PID USER      %CPU  %MEM COMMAND\x1b[0m\r\n");
                for row in 1..rows {
                    screen.push_str(&format!(
                        "\x1b[{row};1H{:>5} dan      \x1b[1;3{}m{:>5.1}\x1b[0m {:>5.1} proc-{}",
                        1000 + row,
                        1 + row % 6,
                        ((frame * 7 + row * 13) % 1000) as f64 / 10.0,
                        ((frame + row) % 100) as f64 / 10.0,
                        (frame + row) % 97
                    ));
                }
                screen.push_str(&format!("\x1b[{rows};1Hframe {frame:>3}"));
                events
                    .blocking_send(TerminalEvent::Output(screen.into_bytes()))
                    .unwrap();
                std::thread::sleep(Duration::from_millis(8));
            }
        },
        |rt| screen_text(rt, pane).contains("frame 299"),
    );
    let top_p99 = report(&format!("{label}: 300 full-screen redraws"), &mut top);

    frames(&mut rt, 5);
    let rested = rt.state.terminal.changes;
    frames(&mut rt, 120);
    let idle = rt.state.terminal.changes - rested;
    println!("frames the terminal asked for at rest: {idle}");
    assert_eq!(idle, 0);
    (cat_p99, top_p99)
}

/// The frame budget: the terminal over an idle thread (the terminal the only thing moving), whole-app
/// frames under 2 ms at p99 for both. Over a thread whose agent is working (its transcript and
/// thinking animation drawing too) the numbers are printed, not held to the budget.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib terminal::tests::frame_budget -- --nocapture"
)]
fn frame_budget() {
    let (cat, top) = budget(crate::thread::scenes::markdown, "idle thread");
    budget(crate::scenes::streaming, "working thread");
    assert!(cat < 2.0, "cat: p99 {cat:.3} ms");
    assert!(top < 2.0, "top: p99 {top:.3} ms");
}
