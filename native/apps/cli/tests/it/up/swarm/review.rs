//! Review a finished dream and exercise the user controls on an unrelated project.
use super::*;

async fn memory_file(
    app: &mut Client,
    project: &ProjectId,
    path: &str,
    revision: Option<u64>,
) -> (u64, String) {
    let Reply::Memory(memory::Reply::File { revision, text, .. }) = app
        .command(Command::Memory(memory::Command::Read {
            project: project.clone(),
            path: path.into(),
            revision,
        }))
        .await
        .unwrap()
    else {
        panic!("memory file")
    };
    (revision, text)
}

pub(super) async fn review_dream(
    app: &mut Client,
    project: &ProjectId,
    run: u64,
    habit: &dream::ProposedHabit,
) {
    let list = || {
        Command::Dream(dream::Command::List {
            project: project.clone(),
        })
    };
    let Reply::Dream(dream::Reply::Runs { runs, .. }) = app.command(list()).await.unwrap() else {
        panic!("dream history")
    };
    let current = runs.iter().find(|r| r.id == run).unwrap();
    let mut before = Vec::new();
    for step in current.revised() {
        let (revision, text) = memory_file(app, project, &step.path, None).await;
        assert_eq!(revision, step.after);
        let original = if step.before == 0 {
            String::new()
        } else {
            memory_file(app, project, &step.path, Some(step.before)).await.1
        };
        assert_ne!(text, original);
        before.push((step.path.clone(), step.after, original));
    }
    assert!(
        !before.is_empty(),
        "the dream should record the deployment finding"
    );
    let Reply::Dream(dream::Reply::Reverted { files, .. }) = app
        .command(Command::Dream(dream::Command::Revert {
            project: project.clone(),
            run,
        }))
        .await
        .unwrap()
    else {
        panic!("dream revert")
    };
    assert_eq!(files.len(), before.len());
    for (path, revision, text) in before {
        assert!(files.contains(&(path.clone(), revision + 1)));
        assert_eq!(memory_file(app, project, &path, None).await, (revision + 1, text));
    }
    let Reply::Dream(dream::Reply::Runs { runs, .. }) = app.command(list()).await.unwrap() else {
        panic!("dream history")
    };
    assert!(
        runs.iter()
            .any(|r| r.id == run && r.state == dream::RunState::Reverted)
    );

    for (action, state) in [
        (memory::HabitAction::Keep, memory::HabitState::Kept),
        (memory::HabitAction::Promote, memory::HabitState::Promoted),
    ] {
        let Reply::Memory(memory::Reply::Listing { habits, .. }) = app
            .command(Command::Memory(memory::Command::Habit {
                project: project.clone(),
                habit: habit.id,
                action,
            }))
            .await
            .unwrap()
        else {
            panic!("habits")
        };
        assert!(habits.iter().any(|h| h.id == habit.id && h.state == state));
    }
    assert!(
        memory_file(app, project, memory::RULES, None)
            .await
            .1
            .contains(habit.text.trim())
    );
    println!(
        "Reverted all {} dream files as new revisions and promoted the proposed habit to Rules.",
        files.len()
    );
}

pub(super) async fn requests(app: &mut Client, project: &ProjectId, dir: &std::path::Path) {
    let text = "Verify the deployment archive";
    let Reply::Memory(memory::Reply::Listing { requests, .. }) = app
        .command(Command::Memory(memory::Command::RequestOpen {
            project: project.clone(),
            text: text.into(),
        }))
        .await
        .unwrap()
    else {
        panic!("request")
    };
    let request = requests.iter().find(|r| r.text == text && r.open).unwrap().id;
    let marker = format!("R-{request}");
    for open in [true, false, true] {
        let (rev, body) = memory_file(app, project, memory::NOTES, None).await;
        assert_eq!(
            body.lines().any(|s| s.contains(&marker) && s.contains(text)),
            open
        );
        if open {
            let refused = app
                .command(Command::Memory(memory::Command::Write {
                    project: project.clone(),
                    path: memory::NOTES.into(),
                    text: "New index".into(),
                    expected_revision: rev,
                }))
                .await
                .unwrap_err();
            assert!(refused.message.contains(&marker));
        }
        app.command(Command::Memory(memory::Command::RequestSet {
            project: project.clone(),
            request,
            open: !open,
        }))
        .await
        .unwrap();
    }
    assert!(
        !memory_file(app, project, memory::NOTES, None)
            .await
            .1
            .contains(&marker)
    );
    let write = |path: &str, text: String| {
        Command::Memory(memory::Command::Write {
            project: project.clone(),
            path: path.into(),
            text,
            expected_revision: 0,
        })
    };
    let out = tempfile::tempdir().unwrap();
    let root = ftll_commander::hub::memory::disk::root(dir, project);
    let link = root.join("topics");
    std::os::unix::fs::symlink(out.path(), &link).unwrap();
    let refused = app
        .command(write("topics/release.md", "release".into()))
        .await
        .unwrap_err();
    assert!(refused.message.contains("symbolic link"), "{}", refused.message);
    assert_eq!(out.path().read_dir().unwrap().count(), 0);
    std::fs::remove_file(link).unwrap();
    assert!(app.command(write("unknown.md", "unknown".into())).await.is_err());
    assert!(
        app.command(write("facts/large.md", "a".repeat(memory::MAX_FILE + 1)))
            .await
            .is_err()
    );
    assert!(!root.join("facts/large.md").exists());
    println!(
        "Request {marker} survived replacement, close and reopen. Invalid paths, a linked folder and an oversized file were refused."
    );
}

pub(super) async fn lifecycle(app: &mut Client, watch: &mut Client, thread: &Thread) {
    let id = CaptainId("triage".into());
    let promote = |id: &CaptainId| {
        Command::Captain(captain::Command::Promote {
            captain: id.clone(),
            thread: thread.id.clone(),
            name: "Triage".into(),
            settings: Default::default(),
            runs_on: Default::default(),
        })
    };
    accepted(app, promote(&id)).await;
    until(watch, "promotion", |h| {
        h.captain(&id)
            .is_some_and(|c| c.thread.as_ref() == Some(&thread.id))
    })
    .await;
    for archived in [true, false] {
        let captain = id.clone();
        accepted(
            app,
            Command::Captain(if archived {
                captain::Command::Archive { captain }
            } else {
                captain::Command::Restore { captain }
            }),
        )
        .await;
        until(watch, "archive state", |h| {
            h.captain(&id).is_some_and(|c| c.archived == archived)
        })
        .await;
    }
    accepted(
        app,
        Command::Captain(captain::Command::Demote { captain: id.clone() }),
    )
    .await;
    until(watch, "demotion", |h| h.captain(&id).is_none()).await;
    let id = CaptainId("triage-two".into());
    accepted(app, promote(&id)).await;
    until(watch, "second promotion", |h| {
        h.captain(&id)
            .is_some_and(|c| c.thread.as_ref() == Some(&thread.id))
    })
    .await;
    accepted(
        app,
        Command::Captain(captain::Command::Delete { captain: id.clone() }),
    )
    .await;
    until(watch, "deletion", |h| h.captain(&id).is_none()).await;
    println!(
        "Promoted, archived, restored and demoted the same thread, then promoted it again and deleted the captain."
    );
}
