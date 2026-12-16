//! Review an outgoing range from the tracking refs on the satellite. A preview
//! never opens a network connection or runs a hook. The push still checks the
//! remote normally, without force.
use std::path::Path;

use super::{actions::push_target, conflict, git_error, ops, run::git};
use ftll_protocol::RpcError;
use ftll_protocol::git::{GitStatus, OutgoingCommit, PushPreview};
use sha2::{Digest, Sha256};

pub(super) struct Range {
    pub head: String,
    pub digest: String,
    pub source: String,
    pub destination: String,
    base: Option<String>,
}

impl Range {
    pub(super) async fn read(dir: &Path, status: &GitStatus) -> Result<Self, RpcError> {
        let (remote, branch, _) = push_target(status)?;
        let source = status
            .branch
            .clone()
            .ok_or_else(|| conflict("Check out a branch before pushing"))?;
        let destination = format!("{remote}/{branch}");
        let head = ops::rev(dir, "HEAD")
            .await
            .ok_or_else(|| conflict("There are no commits to push"))?;
        let tracking = format!("refs/remotes/{destination}");
        let tip = ops::rev(dir, &tracking).await;
        // On the first push only count work since the branch forked from the default.
        let base = if let Some(tip) = &tip {
            Some(tip.clone())
        } else if let Some(base) = status.base.as_deref().filter(|b| *b != source) {
            git(dir, ["merge-base", "--", &head, base])
                .output()
                .await
                .ok()
                .map(|s| s.trim().to_owned())
        } else {
            None
        };
        let url = git(dir, ["remote", "get-url", "--push", "--all", "--", &remote])
            .output()
            .await
            .map_err(git_error)?;
        let mut hash = Sha256::new();
        for part in [
            source.as_str(),
            head.as_str(),
            destination.as_str(),
            tip.as_deref().unwrap_or_default(),
            base.as_deref().unwrap_or_default(),
            url.as_str(),
        ] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        Ok(Self {
            source,
            destination,
            head,
            base,
            digest: format!("{:x}", hash.finalize()),
        })
    }

    pub(super) async fn preview(self, dir: &Path) -> Result<PushPreview, RpcError> {
        let range = self
            .base
            .as_ref()
            .map_or_else(|| self.head.clone(), |base| format!("{base}..{}", self.head));
        let base = match self.base {
            Some(base) => base,
            None => ops::empty_tree(dir).await?,
        };
        let (count, files, log) = tokio::try_join!(
            git(dir, ["rev-list", "--count", &range, "--"]).output(),
            git(
                dir,
                [
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--name-only",
                    "-z",
                    &base,
                    &self.head,
                    "--"
                ]
            )
            .bytes(),
            git(
                dir,
                [
                    "log",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-show-signature",
                    "--shortstat",
                    "--diff-merges=first-parent",
                    "--format=%x00%h%x00%an%x00%s%x00",
                    "-20",
                    &range,
                    "--"
                ]
            )
            .output(),
        )
        .map_err(git_error)?;
        let count: u32 = count
            .trim()
            .parse()
            .map_err(|_| conflict("Git did not return an outgoing commit count"))?;
        let files = files.iter().filter(|&&c| c == 0).count() as u32;
        let mut commits = Vec::new();
        let mut fields = log.split('\0').skip(1);
        while let (Some(short), Some(author), Some(subject), Some(stats)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        {
            let mut additions = 0;
            let mut deletions = 0;
            for item in stats.trim().split(", ") {
                if let Some((n, kind)) = item.split_once(' ')
                    && let Ok(n) = n.parse()
                {
                    if kind.starts_with("insertion") {
                        additions = n;
                    }
                    if kind.starts_with("deletion") {
                        deletions = n;
                    }
                }
            }
            commits.push(OutgoingCommit {
                short: short.chars().take(12).collect(),
                subject: subject.chars().take(256).collect(),
                author: author.chars().take(96).collect(),
                additions,
                deletions,
            });
        }
        if commits.len() != count.min(20) as usize {
            return Err(conflict("Could not read the outgoing commits"));
        }
        Ok(PushPreview {
            source: self.source,
            destination: self.destination,
            count,
            files,
            commits,
            digest: self.digest,
        })
    }
}
