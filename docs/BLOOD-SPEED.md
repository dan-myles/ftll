# Measuring FTLL on a Mac

Run from a clean checkout with OpenCode 2.4.6 available for the fleet exercise.
The script builds release binaries and writes JSON lines. Save runs outside
the checkout and compare the same options on the same machine.

```sh
scripts/blood-speed.py --only scenes --runs 5 > /tmp/ftll-scenes.jsonl
scripts/blood-speed.py --only scenes --runs 5 --baseline /tmp/ftll-scenes.jsonl
scripts/blood-speed.py --only edit
scripts/blood-speed.py --only fleet --turns 0
```

The edit measurement uses a temporary clone. The fleet uses a local model
fixture. Use `--only launch` in a logged-in Mac session to keep the populated
window open through menu installation. A successful snapshot alone does
not exercise that path.

For an unattended soak, use `--only fleet --observe-window` in a graphical
session. It waits for the populated window at launch and samples the process
even if the window is hidden later. Use `--window` for a foreground test
that requires draws throughout. Add `--repeat 59` for 60 bursts of 40 turns
and compare the memory samples after each burst.

## Worker limits

A parked Blood task gives up its turn to run but keeps an OS thread. At a
process limit of 1,024, the runtime allows 254 pool threads. Four idle
worker queues once used all of them, leaving a completed OpenCode response
stuck in the running state. Changing the runnable task limit alone did
not help.

Gateway, executor and tool listeners accept on one task each and start up
to 64 workers on demand. A 65th connection receives HTTP 503. The catalog
child reaper runs separately so it can start even at capacity. See the
[restart check](BLOOD.md) for idle and busy thread limits.
