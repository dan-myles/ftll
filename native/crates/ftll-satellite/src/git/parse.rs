//! Reading what `git` prints. Pure, so every format is tested on its own: `status --porcelain=v2
//! --branch -z`, `for-each-ref`, `worktree list --porcelain -z`, `log` and `diff`.

use ftll_protocol::git::{Commit, DiffFile, FileChange, GitRef, WorktreeInfo};

/// What `git status --porcelain=v2 --branch -z` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `None` before the first commit.
    pub oid: Option<String>,
    /// `None` when detached.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
}

impl Status {
    /// Changes to tracked files, staged or not: what a branch switch would carry or refuse.
    pub fn tracked_changes(&self) -> u32 {
        self.staged + self.unstaged + self.conflicted
    }
}

pub fn status(out: &str) -> Status {
    let mut s = Status::default();
    let mut records = out.split('\0');
    while let Some(record) = records.next() {
        if let Some(header) = record.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" if value != "(initial)" => s.oid = Some(value.to_owned()),
                "branch.head" if value != "(detached)" => s.branch = Some(value.to_owned()),
                "branch.upstream" => s.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for part in value.split_whitespace() {
                        if let Some(n) = part.strip_prefix('+') {
                            s.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            s.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let mut fields = record.splitn(3, ' ');
        match fields.next() {
            Some("1") | Some("2") => {
                let xy = fields.next().unwrap_or("..").as_bytes();
                if xy.first().is_some_and(|x| *x != b'.') {
                    s.staged += 1;
                }
                if xy.get(1).is_some_and(|y| *y != b'.') {
                    s.unstaged += 1;
                }
                if record.starts_with('2') {
                    // A rename's original path is the next record.
                    records.next();
                }
            }
            Some("u") => s.conflicted += 1,
            Some("?") => s.untracked += 1,
            _ => {}
        }
    }
    s
}

/// The format [`refs`] reads: name, HEAD marker, worktree, upstream, commit time.
pub const REF_FORMAT: &str =
    "%(refname)%00%(HEAD)%00%(worktreepath)%00%(upstream:short)%00%(committerdate:unix)";

/// `git for-each-ref --format=REF_FORMAT refs/heads refs/remotes`. `here` is the workspace, so a
/// branch checked out in it isn't reported as taken by another worktree.
pub fn refs(out: &str, here: &str) -> Vec<GitRef> {
    let mut refs = Vec::new();
    for line in out.lines() {
        let mut f = line.split('\0');
        let (Some(full), Some(head), Some(tree), Some(upstream), Some(at)) =
            (f.next(), f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        let (name, remote) = if let Some(name) = full.strip_prefix("refs/heads/") {
            (name.to_owned(), None)
        } else if let Some(name) = full.strip_prefix("refs/remotes/") {
            // `origin/HEAD` is a pointer, not a branch.
            if name.ends_with("/HEAD") || !name.contains('/') {
                continue;
            }
            let remote = name.split('/').next().map(str::to_owned);
            (name.to_owned(), remote)
        } else {
            continue;
        };
        let current = head == "*";
        let worktree = (!tree.is_empty() && !current && tree != here).then(|| tree.to_owned());
        refs.push(GitRef {
            name,
            remote,
            current,
            worktree,
            tracking: None,
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            at: at.trim().parse::<i64>().unwrap_or(0) * 1000,
        });
    }
    refs
}

/// Git runs in the C locale. An empty track field with an upstream means in sync.
pub fn tracking(refs: &mut [GitRef], out: &str) {
    use ftll_protocol::git::Tracking;
    for line in out.lines() {
        let mut fields = line.split('\0');
        let Some(name) = fields.next().and_then(|r| r.strip_prefix("refs/heads/")) else {
            continue;
        };
        let Some(upstream) = fields.next().and_then(|r| r.strip_prefix("refs/remotes/")) else {
            continue;
        };
        let Some(tracking) = fields.next() else { continue };
        let mut counts = Tracking { ahead: 0, behind: 0 };
        let valid = tracking.is_empty()
            || tracking.split(", ").all(|part| {
                let Some((kind, n)) = part.split_once(' ') else {
                    return false;
                };
                let Ok(n) = n.parse() else { return false };
                match kind {
                    "ahead" => counts.ahead = n,
                    "behind" => counts.behind = n,
                    _ => return false,
                }
                true
            });
        if valid
            && let Some(r) = refs
                .iter_mut()
                .find(|r| r.name == name && r.upstream.as_deref() == Some(upstream))
        {
            r.tracking = Some(counts);
        }
    }
}

/// `git worktree list --porcelain -z`. The first is the main worktree.
pub fn worktrees(out: &str) -> Vec<WorktreeInfo> {
    let mut list = Vec::new();
    let mut current: Option<WorktreeInfo> = None;
    for field in out.split('\0') {
        if field.is_empty() {
            list.extend(current.take());
            continue;
        }
        let (key, value) = field.split_once(' ').unwrap_or((field, ""));
        match key {
            "worktree" => {
                list.extend(current.take());
                current = Some(WorktreeInfo {
                    path: value.to_owned(),
                    branch: None,
                    head: None,
                    main: list.is_empty(),
                    ours: false,
                });
            }
            "HEAD" => {
                if let Some(w) = &mut current {
                    w.head = Some(value.to_owned());
                }
            }
            "branch" => {
                if let Some(w) = &mut current {
                    w.branch = Some(value.strip_prefix("refs/heads/").unwrap_or(value).to_owned());
                }
            }
            _ => {}
        }
    }
    list.extend(current);
    list
}

/// The format [`log`] reads.
pub const LOG_FORMAT: &str = "%H%x00%h%x00%s%x00%an%x00%ct%x1e";

pub fn log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|record| {
            let mut f = record.trim_start_matches('\n').split('\0');
            let sha = f.next().filter(|s| !s.is_empty())?.to_owned();
            Some(Commit {
                sha,
                short: f.next()?.to_owned(),
                subject: f.next()?.to_owned(),
                author: f.next()?.to_owned(),
                at: f.next()?.trim().parse::<i64>().ok()? * 1000,
            })
        })
        .collect()
}

/// `git diff` cut into its files, each with its own patch text, change, paths and counts.
pub fn diff(out: &str) -> Vec<DiffFile> {
    let mut files = Vec::new();
    let mut start = None;
    let mut at = 0;
    for line in out.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(from) = start {
                files.push(file(&out[from..at]));
            }
            start = Some(at);
        }
        at += line.len();
    }
    if let Some(from) = start {
        files.push(file(&out[from..]));
    }
    files
}

/// One `diff --git` section.
fn file(patch: &str) -> DiffFile {
    let mut lines = patch.lines();
    let first = lines.next().unwrap_or_default();
    let (mut old, mut new) = git_line_paths(first.strip_prefix("diff --git ").unwrap_or(""));
    let (mut added, mut deleted, mut renamed, mut copied, mut mode) = (false, false, false, false, false);
    let (mut binary, mut additions, mut deletions) = (false, 0u32, 0u32);
    let mut in_hunk = false;
    for line in lines {
        if in_hunk {
            match line.as_bytes().first() {
                Some(b'+') => additions += 1,
                Some(b'-') => deletions += 1,
                _ => {}
            }
            continue;
        }
        if line.starts_with("@@") {
            in_hunk = true;
        } else if line.starts_with("new file mode") {
            added = true;
        } else if line.starts_with("deleted file mode") {
            deleted = true;
        } else if line.starts_with("old mode") || line.starts_with("new mode") {
            mode = true;
        } else if let Some(p) = line.strip_prefix("rename from ") {
            renamed = true;
            old = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("rename to ") {
            renamed = true;
            new = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("copy from ") {
            copied = true;
            old = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("copy to ") {
            copied = true;
            new = Some(unquote(p));
        } else if let Some(p) = line.strip_prefix("--- ") {
            if let Some(p) = side_path(p, "a/") {
                old = Some(p);
            }
        } else if let Some(p) = line.strip_prefix("+++ ") {
            if let Some(p) = side_path(p, "b/") {
                new = Some(p);
            }
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            binary = true;
        }
    }
    let change = if added {
        FileChange::Added
    } else if deleted {
        FileChange::Deleted
    } else if renamed {
        FileChange::Renamed
    } else if copied {
        FileChange::Copied
    } else if mode && additions == 0 && deletions == 0 && !binary {
        FileChange::Mode
    } else {
        FileChange::Modified
    };
    let path = match change {
        FileChange::Deleted => old.clone().or(new.clone()),
        _ => new.clone().or(old.clone()),
    }
    .unwrap_or_default();
    let old_path = matches!(change, FileChange::Renamed | FileChange::Copied)
        .then_some(old)
        .flatten();
    DiffFile {
        path,
        old_path,
        change,
        binary,
        additions,
        deletions,
        patch: Some(patch.to_owned()),
    }
}

/// A `---`/`+++` path: `None` for `/dev/null`.
fn side_path(p: &str, prefix: &str) -> Option<String> {
    let p = p.trim_end_matches('\t');
    let p = unquote(p);
    if p == "/dev/null" {
        return None;
    }
    Some(p.strip_prefix(prefix).map(str::to_owned).unwrap_or(p))
}

/// The two paths in `a/x b/y`. Ambiguous when a path has spaces and isn't quoted; the `---`,
/// `+++` and rename lines that follow settle it whenever the file has them.
fn git_line_paths(rest: &str) -> (Option<String>, Option<String>) {
    if rest.starts_with('"') {
        let (a, tail) = split_quoted(rest);
        let b = unquote(tail.trim_start());
        return (
            Some(a.strip_prefix("a/").unwrap_or(&a).to_owned()),
            Some(b.strip_prefix("b/").unwrap_or(&b).to_owned()),
        );
    }
    // Same path on both sides is the usual case: `a/P b/P`.
    if let Some(body) = rest.strip_prefix("a/") {
        let n = body.len();
        if n > 3 && (n - 3) % 2 == 0 {
            let half = (n - 3) / 2;
            if body.get(half..half + 3) == Some(" b/") && body[..half] == body[half + 3..] {
                let p = body[..half].to_owned();
                return (Some(p.clone()), Some(p));
            }
        }
        if let Some((a, b)) = body.split_once(" b/") {
            return (Some(a.to_owned()), Some(unquote(b)));
        }
    }
    (None, None)
}

fn split_quoted(s: &str) -> (String, &str) {
    let bytes = s.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return (unquote(&s[..=i]), &s[i + 1..]),
            _ => i += 1,
        }
    }
    (unquote(s), "")
}

/// Git's C-style quoting, undone: `"a\tb"`, octal bytes for non-ASCII.
pub fn unquote(s: &str) -> String {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return s.to_owned();
    };
    let mut out = Vec::with_capacity(inner.len());
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&c) = bytes.get(i) else { break };
        i += 1;
        match c {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'0'..=b'7' => {
                let mut n = u32::from(c - b'0');
                for _ in 0..2 {
                    match bytes.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            n = n * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(n as u8);
            }
            other => out.push(other),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests;
