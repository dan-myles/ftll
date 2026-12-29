# FTLL in Blood

The root workspace pins Blood 0.0.26. Each subject has one directory under
`blood/`. Use dotted package names and namespaces. For example,
`blood/protocol/package.blood` names `ftll.protocol` and its files start with
`namespace ftll.protocol`. Add `Dep { name: "ftll.protocol" }` to a consumer's
`deps`. Workspace dependencies resolve by name.

Dependencies point down.

- hosts → ui → client → protocol
- cli → satellite and construct → store and mcp
- satellite → opencode → backend

## Wire JSON

Use `std.json.encode(value)` and `std.json.decode<T>(text)?` throughout.
Implement the same `std.Json` trait for exceptional representations such as
untagged unions and unknown variant fallbacks. Keep shared helpers in
`blood/protocol/wire.blood`. For ordinary records use `@derive(std.Json)`.
Match serde with `@std.Json(tag: "command", rename_all: "snake_case")`
on internally tagged enums, `@std.Json(flatten)` on nested record fields,
and `@std.Json(transparent)` on single-field IDs with a public `value`.
Declare missing-field defaults explicitly. Use `@std.Json(omit_empty)`
only where serde skips the empty value. Unknown object fields are ignored by default.

For flags and counts that serde skips when false or zero, use `.None` for
that default and `.Some(value)` otherwise. Blood writes `.Some(false)` and
`.Some(0)` literally. Keep an explicit false when the wire distinguishes it
from an absent value, as in `Project.git`.

## Commands

Run from the root. Blood 0.0.26 has no format command.

```sh
export PATH="$HOME/.blood/bin:$PATH" BLOOD_JOBS=4
blood pkg lock
blood check blood/protocol
blood lint blood/protocol
blood test blood/protocol
scripts/blood-check.sh
scripts/blood-check.sh --full
```

The script checks packages changed since the merge base with origin/main,
including untracked files. Workspace or lock changes select all packages.
After building, the gate starts a private `ftll up` with OpenCode 2.4.6
on PATH. A local model holds its reply while the gate checks thread counts.
The check requires replies before and after a restart. It normally sets
a process limit of 1,024 for the rehearsal, allowing more when other
processes under the same user need room. It never raises an inherited
limit. Append `--nproc 512` for a manual run with at most 126 carriers.
Run the check separately with
`python3 -Bu scripts/blood-release/restart.py target/blood-check/ftll.cli.main --case normal --check-threads`.
See [Measuring FTLL on a Mac](BLOOD-SPEED.md) for release and edit timings.

If `package.lock` conflicts during a rebase onto main, resolve the package
manifests first, take main's lock and regenerate it.

```sh
git checkout --ours -- package.lock
blood pkg lock
git add package.lock
git rebase --continue
```

## Headless Linux

Run `scripts/blood-linux.sh` on x86_64 or arm64 Linux to check and test the
headless packages. The script selects the native OpenSSL and libsodium
archives in a temporary workspace. Blood 0.0.26 selects library directories
by OS only, and LLD rejects an archive for the wrong architecture.

For a single command, pass Blood arguments to the script. Use an absolute
output path to keep a binary after the temporary workspace is removed.

```sh
scripts/blood-linux.sh test blood/terminals
scripts/blood-linux.sh build ftll.cli.main --dev -o "$PWD/ftll"
scripts/blood-linux.sh build ftll.opencode_smoke.main -o "$PWD/opencode-smoke"
```

Start **Blood Linux** manually in GitHub Actions to run both architectures
on Ubuntu 24.04. It installs the CLI into an empty home, starts Construct
and a satellite with `--no-opencode`, and checks the fleet subscription for
the online machine. It adds a project through Construct and retries the same
request to verify receipt replay. It repeats these checks with `ftll up`.
A separate step runs a live `opencode/big-pickle` session through
the OpenCode driver in a fresh home, without repository credentials.

The `live_cli` check runs by default and sends a prompt through the installed
Construct and satellite. It verifies the assistant response and the completed
run. To check interoperability locally, use `--satellite` to select
a second binary. Both roles use a temporary home and a file keychain.

```sh
python3 scripts/blood-linux-smoke.py ./ftll --satellite ./ftll-reference --opencode "$(command -v opencode)"
```

## Protocol API

Use `ftll.protocol.Command.Core(CoreCommand.ProjectList)` for a core command
or the subject variant, such as `Command.Provider(ftll.protocol.provider.Command.List)`.
The same pattern applies to `Reply` and `Event`. Use `Request.Command(command)`
or `Request.Plain(PlainRequest.SubscribeFleet)` for link requests. The outer
enums preserve the flat JSON tags. `ftll.protocol.encode` adds a final newline.
Use `std.json.encode` for a frame payload without one.
