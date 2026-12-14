//! Snapshots of the Terminal tab: a shell prompt, colourful output, and a split. Each feeds the
//! bytes a shell would print into terminals fed by hand.

use ftll_protocol::ThreadId;
use ftll_protocol::terminal::Size;

use super::{Dir, PaneId};
use crate::app::State;
use crate::git::Tab;

/// About what the floating panel holds at the scenes' window size.
const SIZE: Size = Size::new(44, 34);

const PROMPT: &str = "\x1b[1;36mftll\x1b[0m on \x1b[1;35mmain\x1b[0m \x1b[2m2.1s\x1b[0m\r\n\x1b[32m❯\x1b[0m ";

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

fn prompt_bytes() -> String {
    format!(
        "Last login: Wed Dec  9 09:12:44 on ttys004\r\n{PROMPT}cargo test -q -p ftll-protocol\r\n\r\nrunning 30 tests\r\n..............................\r\n\x1b[32mtest result: ok\x1b[0m. 30 passed; 0 failed\r\n\r\n{PROMPT}"
    )
}

fn colours_bytes() -> String {
    let ls = "\x1b[1;34mapps\x1b[0m        \x1b[1;34mcrates\x1b[0m      \x1b[1;34mdocs\x1b[0m\r\n\
              \x1b[1;34mscripts\x1b[0m     AGENTS.md   Cargo.lock\r\n\
              Cargo.toml  README.md   \x1b[32mbuild.sh\x1b[0m\r\n\
              \x1b[36mCLAUDE.md\x1b[0m -> AGENTS.md\r\n";
    let log = "\x1b[33m*\x1b[0m \x1b[33mb42bd8c\x1b[0m\x1b[33m (\x1b[1;36mHEAD\x1b[0m\x1b[33m -> \x1b[1;32mmain\x1b[0m\x1b[33m)\x1b[0m feat(trust): TLS\r\n\
               \x1b[33m*\x1b[0m \x1b[33me26403e\x1b[0m feat(commander): the mirror\r\n\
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

/// A shell after a test run, at its prompt.
pub fn prompt(s: &mut State) {
    let thread = open(s);
    let pane = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, pane, &prompt_bytes());
}

/// `ls --color`, a git log graph, the 256-colour cube and truecolor, and every text style.
pub fn colours(s: &mut State) {
    let thread = open(s);
    let pane = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, pane, &colours_bytes());
}

/// Two tabs, the first split beside and below.
pub fn split(s: &mut State) {
    let thread = open(s);
    let first = s.terminal.add_offline(&thread, Size::new(21, 34), None);
    feed(s, first, &prompt_bytes());
    let second = s
        .terminal
        .add_offline(&thread, Size::new(21, 16), Some(Dir::Across));
    feed(
        s,
        second,
        &format!(
            "{PROMPT}npm run dev\r\n\r\n  \x1b[32mVITE\x1b[0m ready in 412 ms\r\n\r\n  ➜  Local: \x1b[36mhttp://localhost:5173/\x1b[0m\r\n"
        ),
    );
    let third = s
        .terminal
        .add_offline(&thread, Size::new(21, 16), Some(Dir::Down));
    feed(
        s,
        third,
        &format!(
            "{PROMPT}git status -sb\r\n## \x1b[32mmain\x1b[0m...\x1b[31morigin/main\x1b[0m\r\n \x1b[31mM\x1b[0m crates/ftll-ui/src/lib.rs\r\n\x1b[31m??\x1b[0m notes.md\r\n{PROMPT}"
        ),
    );
    let other = s.terminal.add_offline(&thread, SIZE, None);
    feed(s, other, PROMPT);
    // Back to the split tab, its first pane focused.
    if let Some(group) = s.terminal.threads.get_mut(&thread) {
        group.active = Some(first);
        group.tabs[0].focus = first;
    }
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
