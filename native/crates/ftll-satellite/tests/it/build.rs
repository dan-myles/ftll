//! Builds (F2): a thread's tree reaches a build host as blobs, runs in a warm slot, and comes
//! back as artifacts. The commander's part (carrying blobs between the two machines) is played
//! here by copying the blobs the host lacks, so the bytes it would carry are counted.

use std::path::Path;
use std::process::Command;

use ftll_protocol::build::{BlobRef, DEFAULT_TIMEOUT_SECS, Spec, Start};
use ftll_satellite::build::{host::Host, tree};
use std::sync::Arc;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Copies the blobs `refs` names from `from` to `to` that `to` lacks, as the commander would
/// carry them, returning the bytes carried.
fn carry(from: &Path, to: &Path, refs: &[&Option<BlobRef>]) -> u64 {
    let mut carried = 0;
    for blob in refs.iter().copied().flatten() {
        let target = to.join(blob.blob.as_str());
        if !target.exists() {
            std::fs::copy(from.join(blob.blob.as_str()), &target).unwrap();
            carried += blob.size;
        }
    }
    carried
}

fn start(build: &str, commit: &str, snap: &tree::Snapshot, bundle: Option<&BlobRef>, spec: Spec) -> Start {
    Start {
        build: build.into(),
        project: "app".into(),
        slot: 0,
        commit: commit.into(),
        bundle: bundle.map(|b| b.blob.clone()),
        diff: snap.diff.as_ref().map(|b| b.blob.clone()),
        untracked: snap.untracked.as_ref().map(|b| b.blob.clone()),
        spec,
    }
}

fn spec(command: &str, artifacts: &[&str]) -> Spec {
    Spec {
        command: command.into(),
        artifacts: artifacts.iter().map(|a| (*a).to_owned()).collect(),
        timeout_secs: DEFAULT_TIMEOUT_SECS,
        ..Spec::default()
    }
}

/// A repository of a few thousand files with staged, unstaged, deleted, untracked and ignored
/// changes builds on a host with exactly that tree; the next build of a new commit sends a
/// sliver of the first's bytes and finds the first's ignored outputs in its slot; artifacts come
/// back into the checkout; and a stop ends a running build's process group.
#[tokio::test]
async fn a_dirty_tree_builds_on_a_host_and_the_second_build_sends_almost_nothing() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let (caller_blobs, host_blobs) = (root.path().join("caller-blobs"), root.path().join("host-blobs"));
    for dir in [&repo, &caller_blobs, &host_blobs] {
        std::fs::create_dir_all(dir).unwrap();
    }
    git(&repo, &["init", "-q", "-b", "main"]);
    // About 12 MB over 3,000 files of text that doesn't compress away (xorshift letters).
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for i in 0..3_000 {
        let dir = repo.join(format!("src/m{}", i % 30));
        std::fs::create_dir_all(&dir).unwrap();
        let body: String = (0..4_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                char::from(b'a' + (state % 26) as u8)
            })
            .collect();
        std::fs::write(dir.join(format!("f{i}.txt")), body).unwrap();
    }
    std::fs::write(repo.join(".gitignore"), "target/\n*.log\n").unwrap();
    std::fs::write(repo.join("a.txt"), "committed\n").unwrap();
    std::fs::write(repo.join("gone.txt"), "to delete\n").unwrap();
    std::fs::write(repo.join("staged.txt"), "old\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "one"]);
    // The dirty state: unstaged, staged, deleted, untracked (nested) and ignored.
    std::fs::write(repo.join("a.txt"), "modified\n").unwrap();
    std::fs::write(repo.join("staged.txt"), "new\n").unwrap();
    git(&repo, &["add", "staged.txt"]);
    std::fs::remove_file(repo.join("gone.txt")).unwrap();
    std::fs::create_dir_all(repo.join("notes/deep")).unwrap();
    std::fs::write(repo.join("notes/deep/untracked.txt"), "fresh\n").unwrap();
    std::fs::write(repo.join("debug.log"), "ignored\n").unwrap();

    let host = Arc::new(Host::new(root.path().join("host"), host_blobs.clone()));
    let check = "test \"$(cat a.txt)\" = modified && test \"$(cat staged.txt)\" = new && test ! -e gone.txt \
        && test \"$(cat notes/deep/untracked.txt)\" = fresh && test ! -e debug.log \
        && if test -f target/out.bin; then echo CACHE-HIT; else echo CACHE-MISS; fi \
        && mkdir -p target dist/My.app/Contents && echo built > target/out.bin && echo plist > dist/My.app/Contents/Info.plist \
        && echo BUILD-OK";

    // First build: the host has nothing.
    let snap = tree::snapshot(&repo, &caller_blobs).await.unwrap();
    assert!(snap.diff.is_some() && snap.untracked.is_some());
    let (has, heads) = host.have(&"app".into(), &snap.commit).await.unwrap();
    assert!(!has && heads.is_empty());
    let bundle = tree::bundle(&repo, &caller_blobs, "b1", &snap.commit, &heads)
        .await
        .unwrap();
    let first = carry(
        &caller_blobs,
        &host_blobs,
        &[&Some(bundle.clone()), &snap.diff, &snap.untracked],
    );
    let started = host
        .start(start(
            "b1",
            &snap.commit,
            &snap,
            Some(&bundle),
            spec(check, &["target/*.bin", "dist/*.app"]),
        ))
        .await
        .unwrap();
    assert!(started.running);
    // A resent start joins the run instead of starting another.
    assert!(
        host.start(start(
            "b1",
            &snap.commit,
            &snap,
            Some(&bundle),
            spec("exit 9", &[])
        ))
        .await
        .unwrap()
        .running
    );
    let done = host.wait("b1").await.unwrap();
    let log = std::fs::read_to_string(root.path().join("host/runs/b1/log")).unwrap();
    assert_eq!(done.exit_code, Some(0), "{done:?}\n{log}");
    assert!(log.contains("CACHE-MISS") && log.contains("BUILD-OK"), "{log}");
    assert_eq!(done.log_len, log.len() as u64);
    let mut paths: Vec<(&str, bool)> = done.artifacts.iter().map(|a| (a.path.as_str(), a.dir)).collect();
    paths.sort();
    assert_eq!(paths, [("dist/My.app", true), ("target/out.bin", false)]);

    // Artifacts back in the caller's checkout, under the folder asked for.
    for artifact in &done.artifacts {
        std::fs::copy(
            host_blobs.join(artifact.blob.as_str()),
            caller_blobs.join(artifact.blob.as_str()),
        )
        .unwrap();
    }
    let placed = tree::place(&repo, &caller_blobs, "out", done.artifacts.clone())
        .await
        .unwrap();
    assert_eq!(placed.len(), 2);
    assert_eq!(
        std::fs::read_to_string(repo.join("out/out.bin")).unwrap(),
        "built\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("out/My.app/Contents/Info.plist")).unwrap(),
        "plist\n"
    );
    assert!(
        tree::place(&repo, &caller_blobs, "../escape", done.artifacts.clone())
            .await
            .is_err()
    );
    std::fs::remove_dir_all(repo.join("out")).unwrap();

    // Second build: one more commit with a one-line change; the dirty state is the same.
    git(&repo, &["stash", "-q", "--include-untracked"]);
    std::fs::write(repo.join("src/m0/f0.txt"), "changed\n").unwrap();
    git(&repo, &["commit", "-qam", "two"]);
    git(&repo, &["stash", "pop", "-q"]);
    let again = tree::snapshot(&repo, &caller_blobs).await.unwrap();
    assert_eq!(
        (&again.diff, &again.untracked),
        (&snap.diff, &snap.untracked),
        "the same dirt is the same blobs"
    );
    let (has, heads) = host.have(&"app".into(), &again.commit).await.unwrap();
    assert!(!has);
    assert_eq!(heads, std::slice::from_ref(&snap.commit));
    let thin = tree::bundle(&repo, &caller_blobs, "b2", &again.commit, &heads)
        .await
        .unwrap();
    let second = carry(
        &caller_blobs,
        &host_blobs,
        &[&Some(thin.clone()), &again.diff, &again.untracked],
    );
    assert!(
        second * 100 < first,
        "the second build carried {second} bytes, the first {first}"
    );
    host.start(start("b2", &again.commit, &again, Some(&thin), spec(check, &[])))
        .await
        .unwrap();
    let done = host.wait("b2").await.unwrap();
    let log = std::fs::read_to_string(root.path().join("host/runs/b2/log")).unwrap();
    assert_eq!(done.exit_code, Some(0), "{log}");
    assert!(
        log.contains("CACHE-HIT"),
        "the slot kept the first build's ignored outputs: {log}"
    );
    println!("first build carried {first} bytes, the second {second}");

    // A stop ends a running build and everything it started.
    host.start(start(
        "b3",
        &again.commit,
        &again,
        None,
        spec("sleep 600 & sleep 600; wait", &[]),
    ))
    .await
    .unwrap();
    let mut status = host.status("b3").await.unwrap();
    // Wait until the command itself runs, by its log line, before stopping it.
    let log_path = root.path().join("host/runs/b3/log");
    let ready = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while !std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .contains("$ sleep")
        {
            tokio::task::yield_now().await;
        }
    });
    ready.await.expect("the command started");
    assert!(status.running);
    let daemon = ftll_testkit::Daemon::start(root.path()).await;
    let admission = ftll_satellite::update::Admission::new(&daemon.orchestrator, Some(host.clone()));
    assert_eq!(admission.try_idle().await.unwrap_err(), (0, 1));
    host.stop("b3").await.unwrap();
    status = tokio::time::timeout(std::time::Duration::from_secs(60), host.wait("b3"))
        .await
        .unwrap()
        .unwrap();
    assert!(status.cancelled && !status.running, "{status:?}");
    assert!(
        admission.try_idle().await.is_ok(),
        "finished build released admission"
    );
    // A build this machine doesn't know is not found; one it lost to a restart says so.
    assert!(host.status("nope").await.is_err());
    let restarted = Host::new(root.path().join("host"), host_blobs.clone());
    std::fs::create_dir_all(root.path().join("host/runs/b4")).unwrap();
    let lost = restarted.status("b4").await.unwrap();
    assert!(!lost.running && lost.error.is_some());
}
