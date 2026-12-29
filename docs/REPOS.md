# Repositories

Add a repository by URL, GitHub shorthand or the Construct's repository list.
Choose the machine and destination for a clone. A clone stays pending until
the satellite confirms cancellation. New Project initializes a folder and
creates the first commit. Configure the machine's Git name and email first.

A project may have a managed mirror on the Construct. The satellite checks
the remote identity before reusing a checkout. It holds the working directory
open during Git operations. A picker path must resolve inside that checkout.
An editor lease pins the file through launch. Serialize saves by path.

## Pulling and publishing

Pull fast-forwards the current branch. Resolve divergence separately.
Automatic pull starts off. It requires an idle checkout on its default
branch with an upstream, no local commits ahead and no tracked changes.
Managed checkouts use the Construct mirror.

Review hooks before staging. Recheck the branch, origin and HEAD before
publishing. If a commit succeeded but the push failed, preserve the result
of the commit. Review the remote before retrying a push with an uncertain
outcome. Never start another publish blindly.

GitHub uses the Construct account. GitLab uses glab on the project machine.
Merges bind the reviewed SHA. Cached read-only pages can be up to an hour
old during a rate limit or transport failure. Pulls and publication need
a successful fetch. A worktree offered for an existing review must match
both the branch and head.
