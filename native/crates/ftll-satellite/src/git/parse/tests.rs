use super::*;

#[test]
fn status_reads_branch_upstream_and_counts() {
    let out = concat!(
        "# branch.oid 1f2e3d4c5b6a\0",
        "# branch.head feat/x\0",
        "# branch.upstream origin/feat/x\0",
        "# branch.ab +3 -1\0",
        "1 M. N... 100644 100644 100644 aaa bbb src/staged.rs\0",
        "1 .M N... 100644 100644 100644 aaa bbb src/unstaged.rs\0",
        "1 MM N... 100644 100644 100644 aaa bbb src/both.rs\0",
        "2 R. N... 100644 100644 100644 aaa bbb R100 src/new name.rs\0src/old name.rs\0",
        "u UU N... 100644 100644 100644 100644 aaa bbb ccc src/conflict.rs\0",
        "? notes.txt\0",
        "? 1 M. looks like a record.txt\0",
        "! target/\0",
    );
    let s = status(out);
    assert_eq!(s.oid.as_deref(), Some("1f2e3d4c5b6a"));
    assert_eq!(s.branch.as_deref(), Some("feat/x"));
    assert_eq!(s.upstream.as_deref(), Some("origin/feat/x"));
    assert_eq!((s.ahead, s.behind), (3, 1));
    // staged: staged.rs, both.rs, the rename; unstaged: unstaged.rs, both.rs.
    assert_eq!((s.staged, s.unstaged), (3, 2));
    assert_eq!((s.untracked, s.conflicted), (2, 1));
    assert_eq!(s.tracked_changes(), 6);
}

#[test]
fn status_of_a_new_repository_and_a_detached_head() {
    let fresh = status("# branch.oid (initial)\0# branch.head main\0? a\0");
    assert_eq!(fresh.oid, None);
    assert_eq!(fresh.branch.as_deref(), Some("main"));
    assert_eq!(fresh.upstream, None);
    assert_eq!(fresh.untracked, 1);
    let detached = status("# branch.oid abc\0# branch.head (detached)\0");
    assert_eq!(detached.branch, None);
    assert_eq!(detached.oid.as_deref(), Some("abc"));
}

#[test]
fn a_rename_whose_old_path_looks_like_a_record_is_not_counted_twice() {
    let s = status("2 R. N... 100644 100644 100644 a b R90 new\0? not untracked\0");
    assert_eq!((s.staged, s.untracked), (1, 0));
}

#[test]
fn refs_list_local_and_remote_branches_without_remote_heads() {
    let out = concat!(
        "refs/heads/main\0*\0/repo\0origin/main\x001700000000\n",
        "refs/heads/feat/a\0 \0/data/worktrees/p/a\0\x001700000100\n",
        "refs/heads/feat/b\0 \0\0\x001700000050\n",
        "refs/remotes/origin/HEAD\0 \0\0\x001700000000\n",
        "refs/remotes/origin/main\0 \0\0\x001700000000\n",
        "refs/remotes/origin\0 \0\0\x001700000000\n",
        "refs/tags/v1\0 \0\0\x001700000000\n",
    );
    let refs = refs(out, "/repo");
    let names: Vec<_> = refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["main", "feat/a", "feat/b", "origin/main"]);
    assert!(refs[0].current);
    assert_eq!(refs[0].upstream.as_deref(), Some("origin/main"));
    assert_eq!(refs[0].worktree, None, "checked out here is not elsewhere");
    assert_eq!(refs[1].worktree.as_deref(), Some("/data/worktrees/p/a"));
    assert_eq!(refs[2].worktree, None);
    assert_eq!(refs[3].remote.as_deref(), Some("origin"));
    assert_eq!(refs[1].at, 1_700_000_100_000);
}

#[test]
fn worktree_list_reads_branches_detached_heads_and_the_main_one() {
    let out = concat!(
        "worktree /repo\0HEAD aaa\0branch refs/heads/main\0\0",
        "worktree /data/wt/a b\0HEAD bbb\0branch refs/heads/ftll/a-b\0locked\0\0",
        "worktree /data/wt/c\0HEAD ccc\0detached\0\0",
    );
    let list = worktrees(out);
    assert_eq!(list.len(), 3);
    assert!(list[0].main && !list[1].main && !list[2].main);
    assert_eq!(list[1].path, "/data/wt/a b");
    assert_eq!(list[1].branch.as_deref(), Some("ftll/a-b"));
    assert_eq!(list[2].branch, None);
    assert_eq!(list[2].head.as_deref(), Some("ccc"));
}

#[test]
fn log_reads_records() {
    let out = "aaaa\0aa\0Fix the thing\0Ada\x001700000000\x1e\nbbbb\0bb\0Subject\0with nul-free text\0Bob\x1e\ncccc\0cc\0Last\0Cy\x001700000002\x1e\n";
    let commits = log(out);
    // The middle record has a malformed time (too many fields shift it) and is skipped.
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].sha, "aaaa");
    assert_eq!(commits[0].subject, "Fix the thing");
    assert_eq!(commits[0].at, 1_700_000_000_000);
    assert_eq!(commits[1].short, "cc");
}

const PATCH: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,4 +1,5 @@ fn top()
 fn a() {}
-fn b() {}
+fn b() { 1 }
+++counter;
 fn c() {}
@@ -20,2 +21,2 @@
---- not a header
+--- also not
diff --git a/docs/old name.md b/docs/new name.md
similarity index 90%
rename from docs/old name.md
rename to docs/new name.md
index 3333333..4444444 100644
--- a/docs/old name.md
+++ b/docs/new name.md
@@ -1 +1 @@
-old
+new
diff --git a/logo.png b/logo.png
new file mode 100644
index 0000000..5555555
Binary files /dev/null and b/logo.png differ
diff --git a/gone.txt b/gone.txt
deleted file mode 100644
index 6666666..0000000
--- a/gone.txt
+++ /dev/null
@@ -1,2 +0,0 @@
-one
-two
diff --git a/run.sh b/run.sh
old mode 100644
new mode 100755
diff --git \"a/tab\\there.txt\" \"b/tab\\there.txt\"
new file mode 100644
--- /dev/null
+++ \"b/tab\\there.txt\"
@@ -0,0 +1 @@
+x
";

#[test]
fn diff_cuts_files_and_counts_lines_inside_hunks_only() {
    let files = diff(PATCH);
    let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "src/lib.rs",
            "docs/new name.md",
            "logo.png",
            "gone.txt",
            "run.sh",
            "tab\there.txt"
        ]
    );
    let lib = &files[0];
    assert_eq!(lib.change, FileChange::Modified);
    // `+++counter;` and `---- not a header` are content lines inside hunks.
    assert_eq!((lib.additions, lib.deletions), (3, 2));
    assert!(
        lib.patch
            .as_deref()
            .unwrap()
            .starts_with("diff --git a/src/lib.rs")
    );
    assert!(lib.patch.as_deref().unwrap().ends_with("+--- also not\n"));
}

#[test]
fn diff_reads_renames_binaries_deletions_and_modes() {
    let files = diff(PATCH);
    let rename = &files[1];
    assert_eq!(rename.change, FileChange::Renamed);
    assert_eq!(rename.old_path.as_deref(), Some("docs/old name.md"));
    assert_eq!((rename.additions, rename.deletions), (1, 1));
    let png = &files[2];
    assert_eq!((png.change, png.binary), (FileChange::Added, true));
    assert_eq!((png.additions, png.deletions), (0, 0));
    let gone = &files[3];
    assert_eq!(gone.change, FileChange::Deleted);
    assert_eq!(gone.path, "gone.txt");
    assert_eq!(gone.deletions, 2);
    assert_eq!(files[4].change, FileChange::Mode);
    assert_eq!(files[5].change, FileChange::Added);
}

#[test]
fn a_pure_rename_has_no_hunks() {
    let out = "diff --git a/a.txt b/b.txt\nsimilarity index 100%\nrename from a.txt\nrename to b.txt\n";
    let files = diff(out);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].change, FileChange::Renamed);
    assert_eq!(files[0].path, "b.txt");
    assert_eq!(files[0].old_path.as_deref(), Some("a.txt"));
}

#[test]
fn paths_with_spaces_and_a_b_in_them_split_right() {
    assert_eq!(
        git_line_paths("a/x b/y b/x b/y"),
        (Some("x b/y".into()), Some("x b/y".into()))
    );
    assert_eq!(
        git_line_paths("a/one b/two"),
        (Some("one".into()), Some("two".into()))
    );
}

#[test]
fn unquote_reads_escapes_and_octal_utf8() {
    assert_eq!(unquote("plain"), "plain");
    assert_eq!(unquote("\"a\\tb\\\"c\\\\\""), "a\tb\"c\\");
    assert_eq!(unquote("\"caf\\303\\251\""), "café");
}

#[test]
fn an_empty_diff_has_no_files() {
    assert!(diff("").is_empty());
}
