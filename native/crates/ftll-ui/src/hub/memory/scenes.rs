//! Memory scenes: the live swarm's page on its Memory tab, showing its rules; a file's history
//! with a revision opened to what it changed; and the habits waiting on the user.

use ftll_protocol::hub::memory::{Actor, File, Habit, HabitState, Revision, Section, Summary, UserRequest};

use super::{Listing, MemoryUi, Pick, Shown};
use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const MINUTE: i64 = 60_000;

fn file(path: &str, section: Section, revision: u64, actor: Actor, minutes: i64) -> File {
    File {
        path: path.into(),
        section,
        revision,
        size: 400,
        actor,
        at: SCENE_EPOCH - minutes * MINUTE,
    }
}

fn habit(id: u32, text: &str, state: HabitState, minutes: i64) -> Habit {
    Habit {
        id,
        text: text.into(),
        state,
        actor: Actor::Worker,
        thread: None,
        at: SCENE_EPOCH - minutes * MINUTE,
        updated: SCENE_EPOCH - minutes * MINUTE,
    }
}

fn listing() -> Listing {
    Listing {
        summary: Summary::default(),
        files: vec![
            file("INSTRUCTIONS.md", Section::Rules, 2, Actor::User, 50),
            file("MEMORY.md", Section::Notes, 4, Actor::Pm, 6),
            file("facts/build.md", Section::Facts, 3, Actor::Worker, 12),
            file("facts/opencode.md", Section::Facts, 1, Actor::Worker, 140),
            file("topics/hub.md", Section::Topics, 2, Actor::Pm, 30),
            file("episodic/2026-12-10.md", Section::Journal, 5, Actor::Pm, 4),
        ],
        requests: vec![UserRequest {
            id: 1,
            text: "Keep the old login URL working".into(),
            open: true,
            at: SCENE_EPOCH - 90 * MINUTE,
        }],
        habits: vec![
            habit(1, "Run cargo fmt before every commit.", HabitState::Promoted, 300),
            habit(
                2,
                "Read facts/build.md before starting a build. It lists the flags this machine needs.",
                HabitState::Probation,
                20,
            ),
            habit(3, "Ask before deleting a worktree.", HabitState::Kept, 80),
        ],
    }
}

const RULES: &str = "Work the way this project works.\n\n\
- Work in a worktree; never on `main`.\n\
- Every change runs `cargo fmt --all`, `cargo lint` and `cargo test --workspace` before it is called done.\n\
- No new dependencies without asking.\n\n\
## Habits\n\
- Run cargo fmt before every commit.\n";

/// The memory the scenes show, on `pick`, with what the swarm page needs under it.
fn open(s: &mut State, pick: Pick) {
    crate::hub::scenes::page(s);
    s.hub.memory = MemoryUi {
        open: true,
        project: Some(PROJECT.into()),
        listing: Some(listing()),
        seen: Some(0),
        pick,
        ..MemoryUi::default()
    };
}

/// The Memory tab on the swarm's rules.
pub fn rules(s: &mut State) {
    open(s, Pick::File("INSTRUCTIONS.md".into()));
    s.hub.memory.file = Some(Shown {
        path: "INSTRUCTIONS.md".into(),
        revision: 2,
        text: RULES.into(),
    });
}

/// The notes' history, its newest revision opened to what it changed.
pub fn history(s: &mut State) {
    open(s, Pick::File("MEMORY.md".into()));
    let memory = &mut s.hub.memory;
    memory.file = Some(Shown {
        path: "MEMORY.md".into(),
        revision: 4,
        text: String::new(),
    });
    memory.history = true;
    let revision = |n: u64, actor: Actor, note: &str, minutes: i64| Revision {
        revision: n,
        actor,
        thread: None,
        at: SCENE_EPOCH - minutes * MINUTE,
        note: note.into(),
        size: 300,
    };
    memory.revisions = vec![
        revision(4, Actor::Pm, "edit", 6),
        revision(3, Actor::System, "open R-1", 90),
        revision(2, Actor::Worker, "append", 120),
        revision(1, Actor::Pm, "write", 200),
    ];
    memory.revision = Some(4);
    memory.diff = Some((
        4,
        "@@ -1,6 +1,7 @@\n # Index\n \n-- Build: facts/build.md\n+- Build: facts/build.md (flags for studio)\n+- OpenCode: facts/opencode.md\n - Hub design: topics/hub.md\n \n ## Open requests\n"
            .into(),
    ));
}

/// The habits agents proposed, on probation and kept first.
pub fn habits(s: &mut State) {
    open(s, Pick::Habits);
}

/// The rules open in the editor, after a save found they changed since: the choice, with the
/// other version shown.
pub fn edit(s: &mut State) {
    rules(s);
    conflict(s);
}

fn conflict(s: &mut State) {
    let memory = &mut s.hub.memory;
    memory.draft = rune::TextEdit::new(format!("{RULES}- Ask before deleting a worktree.\n"));
    memory.file = Some(Shown {
        path: "INSTRUCTIONS.md".into(),
        revision: 3,
        text: format!("{RULES}- Ship on Fridays.\n"),
    });
    memory.editing = Some(super::Editing {
        path: "INSTRUCTIONS.md".into(),
        base: 2,
        saving: false,
        conflict: true,
        full: false,
    });
}

/// Compare both copies without saving either, then inspect a new habit.
pub fn compare(s: &mut State) {
    use crate::motion::{Feed, Step};
    rules(s);
    // Picking Habits asks for a fresh listing. Keep the existing one
    // visible while the request is in flight.
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    let toggle = || {
        Step::Act(|s| {
            if let Some(edit) = &mut s.hub.memory.editing {
                edit.full = !edit.full;
            }
        })
    };
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(State::memory_edit)),
        (1.1, Step::Act(conflict)),
        (1.8, toggle()),
        (2.5, toggle()),
        (3.2, Step::Act(super::sheets::close)),
        (3.9, Step::Act(State::memory_cancel_edit)),
        (4.6, Step::Act(|s| s.memory_pick(Pick::Habits))),
        (5.3, Step::Act(|s| s.memory_edit_habit(None))),
        (6.0, Step::Act(super::sheets::close)),
    ]));
}
