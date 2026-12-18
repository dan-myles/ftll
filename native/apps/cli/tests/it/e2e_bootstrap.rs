#![cfg(unix)]

use std::process::Command as Process;

pub(super) fn git(folder: &std::path::Path, args: &[&str]) {
    let status = Process::new("git")
        .args(args)
        .current_dir(folder)
        .env("GIT_AUTHOR_NAME", "e2e")
        .env("GIT_AUTHOR_EMAIL", "e2e@localhost")
        .env("GIT_COMMITTER_NAME", "e2e")
        .env("GIT_COMMITTER_EMAIL", "e2e@localhost")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}
