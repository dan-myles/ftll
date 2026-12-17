# Boat machines

Status: unit V1, 2026-12-15. The construct can rent Boat machines (`provision.*`, protocol 97),
from the CLI, the Machines screen and Settings › Machines. Nothing
has run against the real Boat yet: that is the [live pilot](#live-pilot-checklist), a later step
the user approves. Until then, tests cover it with a mock provider, a fake Boat on loopback, U7's
stand-in GitHub, and an end-to-end run where a real `ftll satellite` stands in for the VM.

Boat ([boat.dev](https://boat.dev)) rents Ubuntu 24.04 VMs by the second. FTLL can rent one and
add it to the fleet as an ordinary Linux satellite. It pairs, takes roles and gets placed like any
other machine. Renting **complements** pairing: a machine you own is still added with `ftll pair`.

A Boat VM is x86_64 Linux with `/dev/kvm` and no GPU. It can run threads, builds and Android
emulators. It is never an iOS or macOS host.

## Set up

1. At [boat.dev](https://boat.dev), create a scoped API key that can manage sandboxes and nothing
   else (see [The key](#the-key)).
2. Open Settings › Machines, choose Manage beside Boat, paste the key and select Connect.
   From the CLI, run `ftll providers boat connect` and paste the key at the hidden prompt or pipe
   it on stdin. FTLL never reads a key from a command line.
3. FTLL checks the key with one read-only call and stores it in the construct's vault.
4. Set the guardrails: `ftll providers boat guard --sizes small,default --ttl 1h --ttl-max 8h
   --running 2 --cap 20`.
5. Add a machine: `ftll machines boat add --name boat-4 --size default --ttl 1h --roles builds`. Then follow it
   with `ftll machines boat`, and act on it with `stop`, `resume`, `drain`, `delete` or `retry`
   and its id.

The optional name appears at Boat and in the fleet. Use up to 40 lowercase letters, digits or
hyphens, starting and ending with a letter or digit. Each live rental needs its own name.
FTLL generates a separate satellite id so you can reuse a deleted rental's name without
inheriting its identity. Retrying the same request returns the original rental.

## The key

Create a custom key with exactly these actions:

```sh
boat api-key create ftll-commander --ttl 90d \
  --actions sandbox.create,sandbox.read,sandbox.update,sandbox.stop,sandbox.resume,sandbox.delete-own,exec
```

| Action | What FTLL uses it for |
| --- | --- |
| `sandbox.create` | Creating a machine |
| `sandbox.read` | Validating the key, reading state, listing FTLL's machines |
| `sandbox.update` | Moving the auto-stop later (`PATCH ttlSeconds`, `extendOnly`) |
| `sandbox.stop`, `sandbox.resume` | Stop and resume |
| `sandbox.delete-own` | Deleting only the machines this key created |
| `exec` | Running the setup script once |

The key gets no `account.*`, `billing.write`, `network.write`, `ssh`, `file.*`, `agent.prompt`,
`desktop`, `host` or snapshot actions. The `ci` preset would also work, but it carries prompt,
file, SSH, desktop and host access that FTLL doesn't need. Give the key an expiry and rotate it
with Replace key.

Open Limits and key scope to see the monthly cap, auto-stop times and allowed sizes.
Without `account.read`, Boat doesn't report the key's scope. FTLL doesn't request this permission.

## Where the key lives

- In the construct's vault, through K2's `SecretStore` (`docs/SECRETS.md`): the OS keychain by
  default, or the operator's vault. Ordinary state, including backups, the event log, the protocol
  and the relay, holds only its `SecretRef` (`provider/boat/api-key`, a scheme and a version).
- The construct resolves it for one HTTP call at a time and sends it only in the `Authorization`
  header to Boat. Satellites, clients and VMs never receive it.
- VMs are created with `noEnv: true`, so they get none of the Boat account's secrets and no
  in-sandbox Boat key either.
- Text from Boat (error messages, command output) passes through a redactor that hides anything
  shaped like a Boat key before it reaches a log or a message.

**Replace** checks the new key first, then swaps it in the vault in one step. **Disconnect**
removes the key and its reference and stops automation. It never stops or deletes a machine; it
tells you how many FTLL machines remain at Boat. They carry the label `ftll.commander=<id>`, so you
can find them in Boat's dashboard, or connect again to manage them here.

## Guardrails

The construct checks these before every create and resume. The check runs in the same database
transaction that records the request, so two racing requests can't both take the last slot.

| Guardrail | Default |
| --- | --- |
| Allowed sizes | `small` (2 vCPU, 4 GB, $0.018/h) and `default` (4 vCPU, 8 GB, $0.036/h) |
| Auto-stop | 1 hour by default, 8 hours at most (Boat allows 30 days) |
| Keep alive while busy | Off. When on, a busy machine's auto-stop moves later, by at most the maximum each time |
| Machines starting or running at once | 2 |
| Monthly spend cap | $20 |

Spend is Boat's list price per size, times the run time FTLL counts: from the moment FTLL sees a
machine starting until it sees it stopped, split by UTC month. A create or resume is refused when
this month's spend plus the new machine's worst case (its size for its whole auto-stop) would pass
the cap. Settings warns at 80%. FTLL's count is conservative: while the construct is down, a
running machine is counted as running.

Machines › Boat machines shows the cost of each running session. Stop keeps the last session's
cost on screen. Resume starts a new session on the same disk. The machine's controls still show
its lifetime cost, and the header totals all rentals for the month. A dash means FTLL has no
session record, which can happen for machines stopped before this update.

## How a machine is made

1. **Intent first.** The construct writes a row with a fresh intent id, an idempotency key
   (`ftll-<intent>`) and the exact request body, after checking the guardrails.
2. **Create.** `POST /sandboxes` with that `Idempotency-Key`, labels `ftll.commander=<commander
   id>` and `ftll.intent=<intent>`, `noEnv: true`, the size and the auto-stop. Retries after a 5xx,
   a 429 or a lost answer send the same key and body, which gets the same VM back.
3. **Provider id.** Saved as soon as Boat answers.
4. **Readiness.** `GET /sandboxes/{id}` with backoff (1 s doubling to 15 s), up to 10 minutes,
   until `ready`, `idle` or `running`.
5. **Verified release.** The construct checks the FTLL release's minisign-signed `SHA256SUMS`
   (U7's `ftll-release`) and takes the SHA-256 of `ftll-x86_64-unknown-linux-gnu.tar.gz` from it.
   OpenCode's `@opencode/cli-linux-x64` tarball is pinned by its npm sha512 integrity. An unsigned
   or tampered release stops here, before anything reaches the VM.
6. **Pairing.** A one-use satellite pairing that expires in 30 minutes, carrying the chosen roles
   (F1's pairing duties). The construct writes them as the machine's own settings when it first
   registers, before placement ever sees it.
7. **Setup.** One `exec` of `bash -s`, with the script on stdin (Boat keeps stdin out of its command
   history). The script downloads both pinned files and refuses either if its hash differs. It
   installs `ftll` and `opencode` in `~/.local/bin`, then runs `ftll join` with the link (never
   echoed; its output goes to a 0600 log). Then it enables lingering, waits for the user's systemd
   bus, and runs `ftll service install --role satellite`. That is a systemd user unit that comes
   back after a reboot and after a resume.
8. **Ready.** Only once the satellite has registered with the construct over iroh and passed its
   health check: its link is up, OpenCode answers, and both versions are the ones FTLL installed.

## Two states

Each machine shows two readouts that are never merged:

- **Provider**: requested, starting, running, stopping, stopped, errored or deleted, with Boat's
  own word beside it.
- **FTLL**: pending, pairing, registered, healthy, degraded or offline.

They can disagree, and the tile shows it when they do. A VM can be running while its satellite is
offline (a crashed service, or a network fault), and a satellite can still read as linked for a
moment after Boat stopped its VM.

## Operations

- **Cancel setup** with `ftll machines boat cancel ID`. Confirm to delete the unfinished VM and
  its disk. The default is No. Scripts must pass `--yes`. Hiding progress or closing the client
  leaves setup running. If Boat is still creating the VM, FTLL waits for the result and then
  removes it. Cancellation survives a Construct restart. Once the machine is ready, Cancel
  refuses so you can review it before choosing Delete.
- **Stop** keeps the disk. Work running on the machine ends. Boat bills nothing while a machine is
  stopped and keeps its disk for at least 14 days.
- **Resume** checks the guardrails, starts the VM, and waits until the same satellite is back and
  healthy. It doesn't pair again: the satellite's identity is on the disk.
- **Drain** stops placing new threads, builds and device leases on the machine (F1's
  `fleet.cordon`), waits up to an hour for running work, then stops or deletes it. Resume lifts
  the cordon.
- **Delete** removes the VM and its disk at Boat, then revokes the satellite. It can't be undone.

Each confirm says what happens to work in progress. Every operation on one machine holds that
machine's lock, and each re-reads the record under it, so a stop racing a delete acts once.

## Reconcile

On every construct start and on a timer:

- **An intent with no provider id**: FTLL lists its own VMs (`label=ftll.commander=<id>`) and adopts
  the one labelled with this intent. If there is none, it creates again with the same idempotency
  key. Looking first matters because Boat forgets idempotency keys after 24 hours.
- **A VM gone from Boat**: confirmed with a direct read, then marked deleted.
- **A VM with this construct's label but no intent FTLL knows**: reported, never touched.
- **Anything without this construct's label** (untagged, or another construct's) is never read
  into the record or acted on. Each listed VM's labels are checked again in FTLL, whatever Boat's
  filter returned.
- An operation that died with the construct (a stop or delete in flight) is cleared. The provider
  state is the truth, and you act again if you still want it.

## Tradeoffs

- **A user-pasted scoped key, not an OAuth app.** The user decided this. It needs no hosted FTLL
  service and the user controls the key's scope and expiry. The cost is a copy-paste step, and a key
  rotation the user drives.
- **The construct decides trust; the VM checks a pinned hash.** Signature checking runs once, on
  the construct, with FTLL's own code. The VM needs only `sha256sum` and `openssl`, not minisign.
  A compromised GitHub can't swap the binary, because the hash came from a signed file. A
  compromised construct could pin anything, but it already holds the key.
- **OpenCode without npm.** Installing the one platform package's binary, pinned by its registry
  integrity, avoids npm resolving anything else at install time. It relies on the package's layout
  (`package/bin/opencode`). The script fails clearly if that changes.
- **Exec, not Boat's `files` or `setupScript`.** Create-time files and scripts are stored with the
  sandbox and would keep a copy of the pairing link. Exec stdin isn't kept.
- **FTLL's own run-time count for spend**, not Boat's billing. The API doesn't expose billing to a
  least-privilege key. The count uses list prices, so plan bonuses and included time make real
  spend lower, never higher.
- **Manual first.** Automatic scale-up for a deep build queue, and scale-down when idle, are left
  for later. They will need this flow to be proven on a live pilot first.

## Assumptions about Boat

Read from docs.boat.dev on 2026-12-14. Each assumption is safe to get wrong: a wrong guess fails
loudly and costs nothing.

- `GET /sandboxes` with an explicit `state` list includes stopped (`archived`) sandboxes. FTLL
  names every state rather than relying on the default.
- `GET /sandboxes?limit=1` is enough to validate a key with only `sandbox.read`.
- A detached command's status reports `running: false` and `exitCode` when it ends.
- `cancelled` sandboxes answer once and then 404. FTLL treats both as deleted.

## Live pilot checklist

The pilot is a later step the user approves. It uses their account, a key they create, and real
money (about $0.04 an hour for a `default` machine).

- [ ] The user creates the key above, with a 1-day expiry, and connects it. Validation shows
      "connected".
- [ ] Set the guardrails to `small` only, 1 running machine, a $2 cap and a 1-hour auto-stop.
- [ ] Add one `small` machine with Builds on. Time each step: create, ready at Boat, setup, ready
      in FTLL.
- [ ] Check in Boat's dashboard that the sandbox has both labels and no environment secrets, and
      that its command history shows `bash -s` with no script body.
- [ ] Run a build through `ftll_build` on it. Check that placement used it and the artifacts came
      back.
- [ ] Check the relay path: was the satellite's link direct or relayed? Note latency.
- [ ] Stop it. Within 10 minutes, then after 10 minutes, resume it. The same satellite is back
      and healthy, with no new pairing.
- [ ] Reboot it (`sudo reboot` over Boat exec). The service comes back by itself.
- [ ] Let the auto-stop fire. The tile shows the provider as stopped and FTLL as offline.
- [ ] Kill the construct during a create, after the intent row exists. On restart it adopts the
      VM and makes no duplicate.
- [ ] Disconnect. The machine is untouched at Boat and the message names it. Connect again, then
      delete the machine.
- [ ] Search the construct's data folder, logs and a backup for the key: zero hits.
- [ ] Compare FTLL's spend figure with Boat's usage for the machine.
- [ ] Revoke the key at Boat.

## Plan

| PR | What |
| --- | --- |
| 1 (#11) | `ftll-provision`: the provider trait, Boat over REST, the mock with faults, the ledger, guardrails, bootstrap, the driver, reconcile, and this doc. Tests on the mock and a fake Boat. |
| 2 (#17) | The construct: the ledger in its database, the key in K2's vault, `Fleet` over its pairing, revoke and fleet health, and the `Pinner` over U7's `ftll-release`. `provision.*` (protocol 97), `ftll providers boat` and `ftll machines boat`, MCP exclusions (renting spends money; the key is a secret), reconcile at start and every 5 minutes, and a refresh of both states every minute. An end-to-end test with a real construct, and a real satellite standing in for the VM. |
| 2b | Roles ride the pairing (F1's duties), and Drain cordons the machine (F1's `fleet.cordon`). |
| 3 (#43) | Settings › Machines › Boat, and the Machines screen's Boat section: provider state and FTLL health as two readouts, auto-stop, cost so far, and Stop, Resume, Drain and Delete with confirms. Limits change from the CLI for now. |
| Later | Bounded automation behind a flag that's off by default: scale-up for a deep build queue, scale-down when idle. |
