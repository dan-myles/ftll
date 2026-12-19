//! Snapshots of the Terminal tab: a shell prompt, colourful output, and a split. Each feeds the
//! bytes a shell would print into terminals fed by hand.

use ftll_protocol::ThreadId;
use ftll_protocol::terminal::Size;

use super::{Dir, PaneId};
use crate::app::State;
use crate::git::Tab;

/// Room for a full prompt before the first PTY resize.
const SIZE: Size = Size::new(75, 32);

const PROMPT: &str = "\x1b[32mdan@iris ~/Developer/ftll ftll/diff-view\x1b[0m\r\n$ ";
const TESTS: &str = "cargo test -p ftll-ui --test it scroll::\r\n\r\n\
    \x1b[34m   Compiling ftll-ui v0.1.0\x1b[0m\r\n\
    \x20   Finished test profile in 2.18s\r\n\
    \x20    Running tests/it/main.rs\r\n\r\n\
    running 8 tests\r\n\
    \x1b[32mtest scroll::resize … ok\r\ntest scroll::anchor … ok\x1b[0m";

fn open(s: &mut State) -> ThreadId {
    crate::scenes::streaming(s);
    s.git.open = true;
    s.git.tab = Tab::Terminal;
    s.selected.clone().expect("the streaming scene selects a thread")
}

fn feed(s: &mut State, pane: PaneId, bytes: &str) {
    let pane = s.terminal.pane_mut(pane).expect("the pane");
    // The title a shell sets, which names the tab.
    pane.session.feed(b"\x1b]0;zsh\x07");
    pane.session.feed(bytes.as_bytes());
    pane.session.refresh();
}

/// Keep the second tab attached while the first shows its shell or split.
fn cargo_tab(s: &mut State, thread: &ThreadId, first: PaneId) {
    let other = s.terminal.add_offline(thread, SIZE, None);
    feed(s, other, "\x1b]0;cargo\x07");
    s.terminal.threads.get_mut(thread).unwrap().active = Some(first);
}

fn colours_bytes() -> String {
    let ls = "\x1b[1;34mapps\x1b[0m        \x1b[1;34mcrates\x1b[0m      \x1b[1;34mdocs\x1b[0m\r\n\
              \x1b[1;34mscripts\x1b[0m     AGENTS.md   Cargo.lock\r\n\
              Cargo.toml  README.md   \x1b[32mbuild.sh\x1b[0m\r\n\
              \x1b[36mCLAUDE.md\x1b[0m -> AGENTS.md\r\n";
    let log = "\x1b[33m*\x1b[0m \x1b[33mb42bd8c\x1b[0m\x1b[33m (\x1b[1;36mHEAD\x1b[0m\x1b[33m -> \x1b[1;32mmain\x1b[0m\x1b[33m)\x1b[0m feat(trust): TLS\r\n\
               \x1b[33m*\x1b[0m \x1b[33me26403e\x1b[0m feat(construct): the mirror\r\n\
               \x1b[33m*\x1b[0m   \x1b[33m5286f34\x1b[0m Merge branch 'git'\r\n\
               \x1b[31m|\x1b[0m\x1b[32m\\\x1b[0m  \r\n\
               \x1b[31m|\x1b[0m \x1b[32m*\x1b[0m \x1b[33m9619b18\x1b[0m feat(link): lanes\r\n\
               \x1b[31m|\x1b[0m\x1b[31m/\x1b[0m  \r\n\
               \x1b[33m*\x1b[0m \x1b[33mb54ade3\x1b[0m feat(ui): design v3\r\n";
    let mut cube = String::new();
    for i in 0..36u8 {
        cube.push_str(&format!("\x1b[48;5;{}m ", 16 + i * 6));
    }
    cube.push_str("\x1b[0m\r\n");
    for i in 0..36u32 {
        let v = i * 7;
        cube.push_str(&format!("\x1b[48;2;{};{};{}m ", 255 - v, 80 + v / 2, v));
    }
    cube.push_str("\x1b[0m\r\n");
    format!(
        "{PROMPT}ls --color\r\n{ls}\r\n{PROMPT}git log --graph --oneline\r\n{log}\r\n{PROMPT}colours\r\n{cube}\x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munderline\x1b[0m \x1b[9mstrike\x1b[0m \x1b[2mdim\x1b[0m \x1b[7minverse\x1b[0m\r\n\r\n{PROMPT}"
    )
}

/// A shell waiting for input.
pub fn prompt(s: &mut State) {
    let thread = open(s);
    let pane = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, pane, PROMPT);
    cargo_tab(s, &thread, pane);
}

pub fn tests(s: &mut State) {
    let thread = open(s);
    let pane = s.terminal.add_offline(&thread, SIZE, None);
    feed(
        s,
        pane,
        &format!(
            "{PROMPT}{TESTS}\r\n\x1b[32mtest scroll::wrap … ok\r\n…\r\n\r\ntest result: ok. 8 passed, 0 failed\x1b[0m\r\n\r\n{PROMPT}"
        ),
    );
    cargo_tab(s, &thread, pane);
}

/// `ls --color`, a git log graph, the 256-colour cube and truecolor, and every text style.
pub fn colours(s: &mut State) {
    let thread = open(s);
    let pane = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, pane, &colours_bytes());
}

/// Test output above a second shell checking the same branch.
pub fn split(s: &mut State) {
    let thread = open(s);
    let first = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, first, &format!("{PROMPT}{TESTS}\x1b[?25l"));
    let second = s.terminal.add_offline(&thread, SIZE, Some(Dir::Down));
    feed(
        s,
        second,
        &format!(
            "{PROMPT}git status\r\n\x1b[34mOn branch ftll/diff-view\x1b[0m\r\nChanges to be committed\r\n\x1b[32m  modified: git/panel.rs\x1b[0m\r\n\r\n{PROMPT}"
        ),
    );
    cargo_tab(s, &thread, first);
}

/// The first terminal closes on the machine while the middle tab has focus.
pub fn tabs(s: &mut State) {
    use crate::motion::{Feed, Step};

    crate::composer::scenes::idle(s);
    s.git.open = true;
    s.git.tab = Tab::Terminal;
    let thread = s.selected.clone().unwrap();
    for title in ["Build", "Tests", "Logs"] {
        let pane = s.terminal.add_offline(&thread, SIZE, None);
        feed(s, pane, &format!("\x1b]0;{title}\x07{PROMPT}"));
    }
    let group = s.terminal.threads.get_mut(&thread).unwrap();
    group.active = Some(group.tabs[1].id);
    s.motion.play(Feed::new(vec![(
        0.5,
        Step::Act(|s| {
            let group = s.terminal.threads.get_mut(s.selected.as_ref().unwrap()).unwrap();
            let first = group.tabs[0].focus;
            group
                .panes
                .get_mut(&first)
                .unwrap()
                .session
                .with(|e| e.status = super::emulator::Status::Closed);
        }),
    )]));
}

/// The Code terminal after the selected tests finish.
pub fn code(s: &mut State) {
    use crate::thread::scenes::{command, reply, user};
    const COMMAND: &str = "cargo test -p ftll-opencode coalesce";
    const RESULT: &str =
        "test result: ok. 5 passed; 0 failed; 0 ignored; 110 filtered out; finished in 0.04s";
    const PROMPT: &str = "\x1b[32mftll\x1b[0m \x1b[33mfeat/first-token\x1b[0m ❯ ";
    crate::scenes::code::completed(
        s,
        6,
        vec![
            user("Run just the coalescer tests."),
            command(COMMAND, RESULT, Some(0)),
            reply(
                "All five tests passed. The two new tests cover the first token arriving immediately and later tokens flushing every 33 ms.",
            ),
        ],
    );
    crate::scenes::code::changes_in_checkout(s);
    let thread = s.selected.clone().unwrap();
    s.git.open = true;
    s.git.tab = Tab::Terminal;
    let mut log = format!("{PROMPT}{COMMAND}\r\nrunning 5 tests\r\n");
    for test in [
        "a_delta_for_another_item_in_the_session_releases_the_first",
        "deltas_for_one_item_join_until_something_else_arrives",
        "first_delta_is_sent_immediately",
        "interleaved_sessions_keep_coalescing",
        "subsequent_text_is_batched_for_33_ms",
    ] {
        log.push_str(&format!("test coalesce::tests::{test} ... \x1b[32mok\x1b[0m\r\n"));
    }
    log.push_str(&format!("\r\n{RESULT}\r\n\r\n{PROMPT}"));
    let first = s.terminal.add_offline(&thread, Size::new(132, 12), None);
    feed(s, first, &log);
    let other = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, other, "\x1b]0;dev\x07");
    s.terminal.threads.get_mut(&thread).unwrap().active = Some(first);
}
