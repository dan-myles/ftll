//! A swarm's memory across a crash at its write boundary: the file is renamed into place before
//! its revision row commits, so a crash between the two leaves the disk ahead of SQLite. The next
//! start puts the disk back to the committed revision (and removes a file no revision committed),
//! the write retried under its request id lands once, and a stale writer is refused.

use ftll_commander::Core;
use ftll_commander::hub::memory::{self, CRASH_AFTER_RENAME, Change, Outcome, Signed, disk};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::{ErrorCode, ProjectId};

fn signed<'a>(project: &'a ProjectId, request: &'a str) -> Signed<'a> {
    Signed {
        project,
        actor: Actor::Worker,
        thread: None,
        request,
        now: 1_000,
    }
}

fn on_disk(core: &Core, project: &ProjectId, path: &str) -> Option<String> {
    disk::read(core.dir(), project, path)
}

#[test]
fn a_crash_between_rename_and_row_leaves_the_committed_revision_and_the_retry_lands_once() {
    let dir = tempfile::tempdir().unwrap();
    let project = ProjectId("prj_crash".into());
    let core = Core::open(dir.path()).unwrap();
    let first = Change::Append {
        path: "facts/a.md".into(),
        text: "one".into(),
        expected: None,
    };
    assert_eq!(
        memory::apply(&core, &signed(&project, "r1"), first),
        Ok(Outcome::Written {
            path: "facts/a.md".into(),
            revision: 1
        })
    );
    // r2 dies after its rename; r3, a new file's first write, too.
    let second = Change::Write {
        path: "facts/a.md".into(),
        text: "two\n".into(),
        expected: 1,
    };
    *CRASH_AFTER_RENAME.lock().unwrap() = Some((project.clone(), "facts/a.md".into()));
    let crashed = memory::apply(&core, &signed(&project, "r2"), second.clone()).unwrap_err();
    assert_eq!(crashed.code, ErrorCode::Internal);
    assert_eq!(on_disk(&core, &project, "facts/a.md").as_deref(), Some("two\n"));
    *CRASH_AFTER_RENAME.lock().unwrap() = Some((project.clone(), "facts/b.md".into()));
    let new = Change::Append {
        path: "facts/b.md".into(),
        text: "never committed".into(),
        expected: None,
    };
    assert!(memory::apply(&core, &signed(&project, "r3"), new).is_err());
    drop(core);

    let core = Core::open(dir.path()).unwrap();
    assert_eq!(on_disk(&core, &project, "facts/a.md").as_deref(), Some("one\n"));
    assert_eq!(on_disk(&core, &project, "facts/b.md"), None);
    let leftovers: Vec<_> = std::fs::read_dir(disk::root(core.dir(), &project).join("facts"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "only a.md: {leftovers:?}");

    // The retry lands as revision 2, and a resend of it changes nothing more.
    let landed = Outcome::Written {
        path: "facts/a.md".into(),
        revision: 2,
    };
    assert_eq!(
        memory::apply(&core, &signed(&project, "r2"), second.clone()),
        Ok(landed.clone())
    );
    assert_eq!(
        memory::apply(&core, &signed(&project, "r2"), second.clone()),
        Ok(landed)
    );
    assert_eq!(on_disk(&core, &project, "facts/a.md").as_deref(), Some("two\n"));
    // The same change under another id is a writer from a stale revision.
    let stale = memory::apply(&core, &signed(&project, "r4"), second).unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(stale.message.contains("at revision 2"), "{}", stale.message);
}
