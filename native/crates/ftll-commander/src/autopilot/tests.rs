//! A real mirror and a restartable commander, with the network boundary under test control.

use super::*;
use crate::autopilot::{control, entries, job};
use ftll_protocol::autopilot::{Command, Reply as Answer};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::queue;
use ftll_protocol::{Event, Reply, RequestId, Seq};

fn linked(core: &mut Core) -> ThreadId {
    let mut sat = ftll_store::Store::open_in_memory(&[]).unwrap();
    let mut project = ftll_satellite::projects::new_project("/src/app".into(), 1);
    project.git = Some(true);
    project.remote = Some("https://github.com/org/app.git".into());
    project.repo = project
        .remote
        .as_deref()
        .and_then(ftll_protocol::repos::RepoKey::remote);
    let thread = ftll_satellite::threads::new_thread(project.id.clone(), "opencode", None, None, 1);
    let id = thread.id.clone();
    let pr = ftll_protocol::git::ThreadPr {
        number: 42,
        url: "https://github.com/org/app/pull/42".into(),
        head: "agent/readme".into(),
        base: "main".into(),
        ..Default::default()
    };
    sat.append_events(vec![
        Event::ProjectAdded { project },
        Event::ThreadCreated { thread },
        Event::ThreadPrLinked {
            thread: id.clone(),
            pr,
        },
    ])
    .unwrap();
    let log = sat.log().clone();
    let link = core
        .register(
            Registration {
                machine: "studio".into(),
                log: log.clone(),
                os: "sim".into(),
                arch: "sim".into(),
                software: "test".into(),
                load: Load::default(),
                backend: None,
                labels: vec![],
                fleet: None,
            },
            "studio".into(),
            1,
        )
        .unwrap();
    core.ingest(&log, link.generation, sat.log_after(Seq(0), 20).unwrap())
        .unwrap();
    id
}

fn due(core: &Core) -> (Binding, i64) {
    let Next::Read(mut batch) = next(core).unwrap() else {
        panic!("expected a scheduled read")
    };
    let read = batch.pop().unwrap();
    (read.binding, read.revision)
}

#[test]
fn opt_in_and_answers_survive_restart_and_inflight_reads_cannot_undo_pause() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(100));
    let thread = linked(&mut core);
    let on = Command::On {
        thread: thread.clone(),
    };
    let first = control(&mut core, &"request".into(), on.clone(), true).unwrap();
    assert!(
        matches!(&first,Reply::Autopilot(Answer::Status(s)) if s.state==State::Off && !s.merge_when_ready)
    );
    control(&mut core, &"duplicate".into(), on.clone(), true).unwrap();
    let questions = entries(&core).unwrap();
    assert_eq!(questions.len(), 1);
    let entry = &questions[0];
    let mut card = entry.decision_card.clone().unwrap();
    card.check(Some(&entry.title), &entry.options).unwrap();
    assert_eq!(card.recommendation.as_ref(), entry.options.first());
    let key = &questions[0].key;
    let yes = queue::Answer::Text {
        text: questions[0].options[1].clone(),
    };
    assert!(matches!(next(&core).unwrap(), Next::Sleep(_)));
    drop(core);
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(101));
    assert_eq!(entries(&core).unwrap(), questions);
    queue_answer(&mut core, key, yes.clone()).unwrap();
    assert_eq!(
        queue_answer(&mut core, key, yes).unwrap(),
        crate::queue::Answered::Again
    );
    assert!(queue_answer(&mut core, key, queue::Answer::Dismiss).is_err());
    assert_eq!(
        control(&mut core, &"request".into(), on.clone(), true).unwrap(),
        first
    );
    let (b, revision) = due(&core);
    assert_eq!(crate::autopilot::snapshot(&core).unwrap()[0].thread, thread);
    control(
        &mut core,
        &"pause".into(),
        Command::Pause {
            thread: thread.clone(),
        },
        false,
    )
    .unwrap();
    control(&mut core, &"resume".into(), on, false).unwrap();
    finish(&mut core, &b, revision, Some(Read::Closed), 1).unwrap();
    let (_, revision) = due(&core);
    control(
        &mut core,
        &"stop-all".into(),
        Command::PauseAll { paused: true },
        false,
    )
    .unwrap();
    assert!(matches!(next(&core).unwrap(), Next::Sleep(_)));
    control(
        &mut core,
        &"resume-all".into(),
        Command::PauseAll { paused: false },
        false,
    )
    .unwrap();
    finish(&mut core, &b, revision, Some(Read::Closed), 1).unwrap();
    for _ in 0..3 {
        let (_, revision) = due(&core);
        finish(&mut core, &b, revision, Some(Read::Incomplete), 1).unwrap();
        core.set_clock(Some(core.now() + 10 * MINUTE));
    }
    let questions = entries(&core).unwrap();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].detail.contains("https://github.com/org/app/pull/42"));
    queue_answer(&mut core, &questions[0].key, queue::Answer::Dismiss).unwrap();
    let (_, revision) = due(&core);
    finish(&mut core, &b, revision, Some(Read::Incomplete), 1).unwrap();
    assert!(entries(&core).unwrap().is_empty());
    let running = job(core.conn(), &thread).unwrap().unwrap();
    assert_eq!(
        (running.state, running.turns, running.spent),
        (State::NeedsYou, 0, 0)
    );
    assert_eq!(
        core.conn()
            .query_row(
                "SELECT count(*) FROM captain_inbox WHERE origin LIKE 'autopilot:%'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    control(&mut core, &"off".into(), Command::Off { thread }, false).unwrap();
    assert!(matches!(next(&core).unwrap(), Next::Sleep(_)));
}

fn queue_answer(
    core: &mut Core,
    key: &str,
    answer: queue::Answer,
) -> Result<crate::queue::Answered, ftll_protocol::RpcError> {
    crate::queue::answer(core, key, answer, core.now())
}

#[test]
fn a_review_decision_leaves_independent_work_and_bounded_retries() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let thread = linked(&mut core);
    let mut job = Job::new(Binding::resolve(&core, &thread).unwrap(), 0);
    job.start(0);
    let mut view = failing();
    job.record(Read::Open(view.clone()), 1);
    assert_eq!(job.pending.as_ref().unwrap().key, "check/ci/tests");
    assert_eq!(job.decisions.len(), 1);
    for n in 2..=9 {
        job.record(Read::Open(view.clone()), n);
    }
    assert_eq!(job.interval, MINUTE);
    view.updated = Some(-31 * MINUTE);
    job.record(Read::Open(view.clone()), 9);
    assert_eq!(job.interval, 5 * MINUTE);
    view.pending_checks = true;
    job.record(Read::Open(view.clone()), 9);
    assert_eq!(job.interval, MINUTE);
    assert_eq!(job.decisions.len(), 1);
    job.attempts.insert("check/ci/tests".into(), 3);
    view.head = "c".repeat(40);
    view.causes[1].evidence = "43".into();
    job.record(Read::Open(view.clone()), 10);
    assert!(job.pending.is_none());
    assert_eq!(job.decisions.len(), 2);
    job.record(Read::Limited(500_000), 11);
    assert_eq!((job.due, job.errors), (500_000, 0));
    view.causes.clear();
    view.clean = true;
    view.green = true;
    view.passed = 1;
    job.record(Read::Open(view), 500_001);
    assert_eq!(job.state, State::Ready);
    assert!(job.decisions.is_empty());
}

/// The viewer has a local owner's scopes. A tool still has to ask before starting.
#[tokio::test]
async fn the_owner_tool_cannot_approve_its_own_start_and_only_complete_evidence_is_green() {
    use crate::tools::{Tools, agent::Outside};
    use ftll_protocol::Command as Wire;
    use http_body_util::{BodyExt, Full};
    use hyper::body::Bytes;
    use serde_json::{Value, json};
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let commander = Commander::open(dir.path(), "test").await.unwrap();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    commander.repos().github.point_at(&url, Arc::new(|| None));
    let thread = commander.with(|inner| linked(&mut inner.core)).await;
    let outside = Outside {
        name: "test".into(),
        device: None,
        scopes: vec![],
    };
    let result = Tools::call_outside(
        &commander,
        outside.clone(),
        "propose".into(),
        "autopilot".into(),
        json!({"action":"on","thread":thread}),
    )
    .await;
    assert!(!result.error, "{}", result.text);
    let entry = commander.read(entries).await.unwrap().pop().unwrap();
    let answer = queue::Answer::Text {
        text: entry.options[1].clone(),
    };
    let result = Tools::call_outside(
        &commander,
        outside,
        "bypass".into(),
        "queue".into(),
        json!({"action":"answer","entry":entry.key,"answer":answer}),
    )
    .await;
    assert!(
        result.error && result.text.contains("Only a person"),
        "{}",
        result.text
    );
    assert_eq!(
        commander.read(entries).await.unwrap(),
        std::slice::from_ref(&entry)
    );
    assert_eq!(commander.repos().github.sent(), 0);

    let head = "a".repeat(40);
    let base = "b".repeat(40);
    let page = json!({"pageInfo":{"hasNextPage":false,"hasPreviousPage":false},"nodes":[]});
    let rollup = json!({"state":"SUCCESS","contexts":{
        "pageInfo":{"hasNextPage":false},"nodes":[{"name":"test","status":"COMPLETED","conclusion":"SUCCESS",
        "checkSuite":{"app":{"slug":"other"}}}]}});
    let mut data = json!({"viewer":{"login":"me"},"repository":{"defaultBranchRef":{"name":"main"},
        "pullRequest":{"id":"P","number":42,"headRefName":"agent/readme","baseRefName":"main",
        "headRefOid":head,"baseRefOid":base,"state":"OPEN","isCrossRepository":false,"isDraft":false,
        "mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":null,
        "headRef":{"branchProtectionRule":null},"baseRef":{"branchProtectionRule":{
            "requiresStatusChecks":true,"requiredStatusChecks":[{"context":"test","app":{"slug":"ci"}}]}},
        "files":page,"reviews":page,"reviewThreads":page,"comments":page,
        "commits":{"nodes":[{"commit":{"oid":head,"statusCheckRollup":rollup}}]}}}});
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Value>(6);
    let fake = tokio::spawn(async move {
        while let Some(reply) = rx.recv().await {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(60), server.accept())
                .await
                .unwrap()
                .unwrap();
            let service =
                hyper::service::service_fn(|request: hyper::Request<hyper::body::Incoming>| async {
                    if request.uri().path() == "/graphql" {
                        let body = request.into_body().collect().await.unwrap().to_bytes();
                        let request: Value = serde_json::from_slice(&body).unwrap();
                        assert_eq!(
                            request["variables"],
                            json!({"owner":"org","repo":"app","number":42})
                        );
                        assert!(request["query"].as_str().unwrap().starts_with("query Autopilot"));
                    } else {
                        assert_eq!(
                            request.uri().path(),
                            format!("/repos/org/app/compare/{base}...{head}")
                        );
                    }
                    Ok::<_, std::convert::Infallible>(
                        hyper::Response::builder()
                            .header("connection", "close")
                            .body(Full::new(Bytes::from(reply.to_string())))
                            .unwrap(),
                    )
                });
            hyper::server::conn::http1::Builder::new()
                .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                .await
                .unwrap();
        }
    });
    let mut signal = commander.hub_signal().subscribe();
    let accepted = Wire::Queue(queue::Command::Answer {
        entry: entry.key,
        answer,
    });
    crate::server::router::command(
        &commander,
        "human".into(),
        accepted,
        ftll_protocol::placement::Delivery::Now,
    )
    .await
    .unwrap();
    let check = "/repository/pullRequest/commits/nodes/0/commit/statusCheckRollup/contexts";
    for step in 0..3 {
        if step > 0 {
            let id = thread.clone();
            commander.read(move |core| wake(core, &id)).await;
        }
        let checks = data.pointer_mut(check).unwrap();
        checks["pageInfo"]["hasNextPage"] = json!(step == 1);
        if step == 2 {
            checks["nodes"][0]["checkSuite"]["app"]["slug"] = json!("ci");
        }
        tx.send(json!({"data":data})).await.unwrap();
        if step == 0 {
            // The next two observations compare the same immutable pair.
            tx.send(json!({"behind_by":0,"ahead_by":1})).await.unwrap();
        }
        let id = thread.clone();
        let status = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let id = id.clone();
                let job = commander
                    .read(move |core| job(core.conn(), &id))
                    .await
                    .unwrap()
                    .unwrap();
                if match step {
                    0 => job.observed.is_some(),
                    1 => job.errors == 1,
                    _ => job.state == State::Ready,
                } {
                    break job;
                }
                signal.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert_eq!(status.state == State::Ready, step == 2);
    }
    drop(tx);
    fake.await.unwrap();
}

fn failing() -> Observation {
    Observation {
        updated: None,
        pending_checks: false,
        id: "P".into(),
        head: "a".repeat(40),
        base: "b".repeat(40),
        draft: false,
        conflicts: false,
        ahead: 1,
        behind: 0,
        passed: 0,
        checks: 1,
        green: false,
        clean: false,
        author_owned: false,
        merge_allowed: false,
        last_reply: Default::default(),
        files: vec!["src/app.rs".into()],
        causes: vec![
            observe::Cause {
                key: "review/1".into(),
                evidence: "c1".into(),
                summary: "Change access?".into(),
                ask: true,
            },
            observe::Cause {
                key: "check/ci/tests".into(),
                evidence: "42".into(),
                summary: "Test failed".into(),
                ask: false,
            },
        ],
    }
}

#[tokio::test]
async fn a_rejected_edit_leaves_no_trace_and_a_rebase_preserves_the_new_base() {
    use crate::autopilot::candidate::Index;
    use crate::repos::mirror::git;
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let thread = linked(&mut core);
    let mut job = Job::new(Binding::resolve(&core, &thread).unwrap(), 0);
    let repo = dir.path().join("test.git");
    git(
        dir.path(),
        &["init", "--bare", "--initial-branch=main", "test.git"],
    )
    .await
    .unwrap();
    let index = Index::new(repo.clone()).await.unwrap();
    let mut view = failing();
    view.files = vec!["story.txt".into(), ".github/workflows/check.yml".into()];
    job.scope = Some(view.files.clone());
    let base = index.test_commit(None, "root.txt", "Base").await;
    let make = async |name: &str, body: &str, parent: &str| {
        let builder = Index::new(repo.clone()).await.unwrap();
        builder.test_commit(Some(parent), name, body).await
    };
    view.head = make("story.txt", "Rain falls daily.\n", &base).await;
    view.base = base.clone();
    let check = &view.causes[1];
    let patch = |path: &str, old: &str, new: &str| {
        format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-{old}\n+{new}\n")
    };
    for bad in [
        patch(".github/workflows/check.yml", "test", "true"),
        patch("story.txt", "Rain falls daily.", "Rain falls daily.  "),
        patch("story.txt", "Rain falls daily.", "#[ignore]"),
        patch("story.txt", "Rain falls daily.", "   "),
    ] {
        assert!(index.prepare(&job, &view, check, &bad).await.is_err());
    }
    let workflow = ".github/workflows/check.yml";
    let mut ci = view.clone();
    ci.head = make(workflow, "runs-on: ubuntu-22.04\n", &view.head).await;
    let fix = patch(workflow, "runs-on: ubuntu-22.04", "runs-on: ubuntu-24.04");
    let proposed = index.prepare(&job, &ci, check, &fix).await.unwrap();
    assert!(proposed.workflow && !proposed.large());
    let diff = index.diff(&ci.head, &proposed.oid).await.unwrap();
    assert!(diff.contains(workflow) && diff.contains("+runs-on: ubuntu-24.04"));
    for bad in ["continue-on-error: true", "env: secret"] {
        let unsafe_edit = patch(workflow, "runs-on: ubuntu-22.04", bad);
        assert!(index.prepare(&job, &ci, check, &unsafe_edit).await.is_err());
    }
    let good = patch("story.txt", "Rain falls daily.", "Rain falls weekly.");
    let two = make("second.txt", "Wind blows.\n", &view.head).await;
    let mut multi = view.clone();
    multi.head = two;
    multi.files.push("second.txt".into());
    job.scope = Some(multi.files.clone());
    let both = format!("{good}{}", patch("second.txt", "Wind blows.", "Wind stops."));
    let change = index.prepare(&job, &multi, check, &both).await.unwrap();
    assert_eq!((change.files, change.lines), (2, 4));
    assert!(!change.large());
    let change = index.prepare(&job, &view, check, &good).await.unwrap();
    assert!(!change.rewrite);
    assert_eq!(
        git(&repo, &["show", &format!("{}:story.txt", change.oid)])
            .await
            .unwrap(),
        "Rain falls weekly.\n"
    );
    view.head = change.oid;
    view.base = make("other.txt", "New upstream change.\n", &base).await;
    view.author_owned = true;
    let cause = observe::Cause {
        key: "base".into(),
        evidence: view.base.clone(),
        summary: "Rebase".into(),
        ask: false,
    };
    let rebased = index.prepare(&job, &view, &cause, "").await.unwrap();
    assert!(rebased.rewrite);
    git(&repo, &["merge-base", "--is-ancestor", &view.base, &rebased.oid])
        .await
        .unwrap();
    for (name, expected) in [
        ("story.txt", "Rain falls weekly.\n"),
        ("other.txt", "New upstream change.\n"),
    ] {
        assert_eq!(
            git(&repo, &["show", &format!("{}:{name}", rebased.oid)])
                .await
                .unwrap(),
            expected
        );
    }
    assert!(git(&repo, &["show-ref"]).await.is_err());
}

#[test]
fn a_crash_after_acceptance_charges_one_turn_and_a_late_reply_cannot_resume_it() {
    use crate::autopilot::ledger;
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(500));
    let thread = linked(&mut core);
    control(
        &mut core,
        &"on".into(),
        Command::On {
            thread: thread.clone(),
        },
        false,
    )
    .unwrap();
    let (b, revision) = due(&core);
    // A proposal needs the machine's acknowledgment of the current epoch.
    core.conn()
        .execute("UPDATE autopilot_delivery SET due=NULL", [])
        .unwrap();
    finish(&mut core, &b, revision, Some(Read::Open(failing())), 1).unwrap();
    let claim = ledger::next(&core).unwrap().unwrap();
    assert!(claim.work.current(&core).unwrap());
    wake(&core, &thread);
    assert!(
        !claim.work.current(&core).unwrap(),
        "a newer PR event invalidates the old proposal"
    );
    assert_eq!(
        crate::chief::guard::tokens(core.conn(), 500).unwrap(),
        (0, 50_000)
    );
    assert!(matches!(next(&core).unwrap(), Next::Sleep(_)));
    let stale = claim.work.lease.epoch;
    control(
        &mut core,
        &"pause".into(),
        Command::Pause {
            thread: thread.clone(),
        },
        false,
    )
    .unwrap();
    assert!(!claim.work.current(&core).unwrap());
    let latest: i64 = core
        .conn()
        .query_row("SELECT epoch FROM autopilot_delivery WHERE paused=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(latest > stale);
    drop(core);
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(501));
    let recovered = ledger::next(&core).unwrap().unwrap();
    assert_eq!(recovered.work.id(), claim.work.id());
    assert!(ledger::settle(&mut core, &recovered.work, Some(1234)).unwrap());
    assert!(!ledger::settle(&mut core, &claim.work, Some(1234)).unwrap());
    let held = job(core.conn(), &thread).unwrap().unwrap();
    assert!(held.paused);
    assert_eq!(
        (held.turns, held.spent, held.attempts["check/ci/tests"]),
        (1, 1234, 1)
    );
}

#[test]
fn the_review_digest_survives_restart_even_before_the_construct_has_a_session() {
    use crate::autopilot::{ledger, work};
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    let thread = linked(&mut core);
    let mut view = failing();
    view.causes.clear();
    view.passed = view.checks;
    view.clean = true;
    view.green = true;
    for i in 0..2 {
        core.set_clock(Some(100 + i));
        control(
            &mut core,
            &RequestId(format!("on-{i}")),
            Command::On {
                thread: thread.clone(),
            },
            false,
        )
        .unwrap();
        core.conn()
            .execute("UPDATE autopilot_delivery SET due=NULL", [])
            .unwrap();
        let (b, revision) = due(&core);
        finish(&mut core, &b, revision, Some(Read::Open(view.clone())), 1).unwrap();
        let claim = ledger::next(&core).unwrap().unwrap();
        assert!(!claim.work.merge && claim.work.cause.is_none());
        work::finish(&mut core, &claim.work, work::Outcome::Ready).unwrap();
        drop(core);
        core = Core::open(dir.path()).unwrap();
        let job = job(core.conn(), &thread).unwrap().unwrap();
        assert_eq!(job.state, State::Ready);
        assert_eq!(job.handed.as_ref(), Some(&view.head));
        for sql in [
            "SELECT count(*) FROM queue_notices WHERE level='digest' AND id LIKE 'ap-ready-%'",
            "SELECT count(*) FROM captain_inbox WHERE origin LIKE 'ap-ready-%'",
        ] {
            assert_eq!(core.conn().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        }
        control(
            &mut core,
            &RequestId(format!("off-{i}")),
            Command::Off {
                thread: thread.clone(),
            },
            false,
        )
        .unwrap();
    }
}

#[tokio::test]
async fn a_review_survives_restart_and_authorizes_one_push_at_the_original_tip() {
    use crate::autopilot::{candidate::Index, ledger, work};
    use crate::repos::{carry::push_pinned, mirror::git};
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(100));
    let thread = linked(&mut core);
    control(
        &mut core,
        &"on".into(),
        Command::On {
            thread: thread.clone(),
        },
        false,
    )
    .unwrap();
    core.conn()
        .execute("UPDATE autopilot_delivery SET due=NULL", [])
        .unwrap();
    let mut view = failing();
    view.causes.remove(0);
    let repo = dir.path().join("review.git");
    let remote = dir.path().join("remote.git");
    for path in [&repo, &remote] {
        git(dir.path(), &["init", "--bare", path.to_str().unwrap()])
            .await
            .unwrap();
    }
    let url = remote.to_str().unwrap();
    let index = Index::new(repo.clone()).await.unwrap();
    let path = ".github/workflows/ci.yml";
    view.files = vec![path.into()];
    view.head = index.test_commit(None, path, "runs-on: ubuntu-22.04\n").await;
    let branch = "refs/heads/agent/readme";
    git(&repo, &["push", url, &format!("{}:{branch}", view.head)])
        .await
        .unwrap();
    let (b, revision) = due(&core);
    finish(&mut core, &b, revision, Some(Read::Open(view.clone())), 1).unwrap();
    let claim = ledger::next(&core).unwrap().unwrap();
    assert!(ledger::settle(&mut core, &claim.work, Some(1234)).unwrap());
    let patch = format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-runs-on: ubuntu-22.04\n+runs-on: ubuntu-24.04\n"
    );
    let job_before = job(core.conn(), &thread).unwrap().unwrap();
    let candidate = index
        .prepare(&job_before, &view, &view.causes[0], &patch)
        .await
        .unwrap();
    let mut large = candidate.clone();
    large.files = 8;
    large.lines = 400;
    large.deleted = 200;
    assert!(!large.large());
    large.files = 9;
    assert!(large.large());
    large.files = 2;
    large.lines = 401;
    assert!(large.large());
    let reviewed_oid = candidate.oid.clone();
    work::finish(&mut core, &claim.work, work::Outcome::Review(candidate)).unwrap();
    drop(core);
    let mut core = Core::open(dir.path()).unwrap();
    core.set_clock(Some(101));
    let entry = entries(&core).unwrap().pop().unwrap();
    assert!(entry.detail.contains("workflow"));
    use crate::autopilot::decisions::reviewed;
    use ftll_protocol::autopilot as ap;
    assert_eq!(entry.options, ["Keep on hold", "Check again", ap::ALLOW]);
    assert_eq!(entry.recommended, Some(0));
    let (_, start, oid) = reviewed(&core, &thread, &entry.key).unwrap();
    assert_eq!(start, view.head);
    assert_eq!(oid, reviewed_oid);
    assert!(
        index
            .diff(&start, &oid)
            .await
            .unwrap()
            .contains("+runs-on: ubuntu-24.04")
    );
    assert!(queue_answer(&mut core, &entry.key, ap::allow(&"d".repeat(40))).is_err());
    assert!(
        queue_answer(
            &mut core,
            &entry.key,
            queue::Answer::Text {
                text: ap::ALLOW.into()
            }
        )
        .is_err()
    );
    entry
        .decision_card
        .clone()
        .unwrap()
        .check(Some(&entry.title), &entry.options)
        .unwrap();
    queue_answer(
        &mut core,
        &entry.key,
        queue::Answer::Text {
            text: entry.options[1].clone(),
        },
    )
    .unwrap();
    let (_, revision) = due(&core);
    finish(&mut core, &b, revision, Some(Read::Open(view.clone())), 1).unwrap();
    assert!(
        ledger::next(&core).unwrap().is_none(),
        "Check again did not publish"
    );
    let current = entries(&core).unwrap().pop().unwrap();
    assert_ne!(current.key, entry.key);
    assert!(reviewed(&core, &thread, &entry.key).is_err());
    assert!(queue_answer(&mut core, &entry.key, ap::allow(&oid)).is_err());
    queue_answer(&mut core, &current.key, ap::allow(&oid)).unwrap();
    assert_eq!(
        queue_answer(&mut core, &current.key, ap::allow(&oid)).unwrap(),
        crate::queue::Answered::Again
    );
    let (_, revision) = due(&core);
    finish(&mut core, &b, revision, Some(Read::Open(view.clone())), 1).unwrap();
    let resumed = ledger::next(&core).unwrap().unwrap();
    assert_eq!(crate::chief::guard::tokens(core.conn(), 101).unwrap(), (1234, 0));
    let mut moved = job(core.conn(), &thread).unwrap().unwrap();
    assert!(moved.reviews["check/ci/tests"].approved);
    let mut changed = view.clone();
    changed.head = "e".repeat(40);
    moved.record(Read::Open(changed), 102);
    assert!(moved.reviews.is_empty());
    let w = &resumed.work;
    assert!(!w.claim_push(&mut core, &oid).unwrap(), "checks still pending");
    core.conn()
        .execute(
            "UPDATE autopilot_work SET phase='checks' WHERE request=?1",
            [w.id()],
        )
        .unwrap();
    assert!(!w.claim_push(&mut core, &view.head).unwrap(), "different commit");
    assert!(w.claim_push(&mut core, &oid).unwrap());
    assert!(!w.claim_push(&mut core, &oid).unwrap(), "grant consumed");
    push_pinned(&repo, &b.repo, url, &b.branch, &view.head, &oid)
        .await
        .unwrap();
    assert_eq!(git(&remote, &["rev-parse", branch]).await.unwrap().trim(), oid);
    let later = index
        .test_commit(Some(&oid), path, "runs-on: ubuntu-latest\n")
        .await;
    assert!(
        push_pinned(&repo, &b.repo, url, &b.branch, &view.head, &later)
            .await
            .is_err()
    );
    assert_eq!(git(&remote, &["rev-parse", branch]).await.unwrap().trim(), oid);
    work::finish(
        &mut core,
        w,
        work::Outcome::Published(oid.clone(), "Fix workflow".into()),
    )
    .unwrap();
    view.head = oid;
    let (_, revision) = due(&core);
    finish(&mut core, &b, revision, Some(Read::Open(view)), 1).unwrap();
    let updated = job(core.conn(), &thread).unwrap().unwrap();
    assert!(updated.reviews.is_empty());
    assert_eq!(updated.turns, 1);
    assert_eq!(
        crate::chief::guard::tokens(core.conn(), 101).unwrap(),
        (1234, 50_000)
    );
}
