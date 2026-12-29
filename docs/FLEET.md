# Machines and worker tools

Start with [headless setup](HEADLESS.md). In Settings › Worker tools set
defaults for threads, builds, devices and 3D. A machine override survives
default changes. Choose Use default to clear it. Offline machines show the
last reported state. Check the reason in an unavailable cell before installing
anything. Setup rechecks the host and verifies the installer digest.

## Moving work

The destination checks repository identity and pinned accounts before import.
A move that interrupts an agent records Stop before contacting OpenCode and
waits up to a minute for completion. A send racing the freeze can leave work
on the source. The desktop holds new sends until ownership is clear.
Wait for confirmation before retrying a move.

A remote SSH target is remembered after registration. Removing it saves the
new list before disconnecting, so it cannot return on restart. Check host
keys rather than bypassing verification. Reconnect backs off from one second
to a minute and resets after thirty seconds of stable service.

## Builds and devices

Dispatch is recorded before sending. A private build checks the current
host, link, project, thread, cancellation and stored specification before
releasing credentials. Save only scrubbed output. Withhold output over 1 MiB.
Do not signal a process after restart based on a saved PID alone.

Simlock can already own the user session for another project. Check the
current lease before retrying. Keep a VideoToolbox decoder on one worker.
Retain a frame across a UI handoff and release it exactly once, even if the
view skips it. Baku must save and publish an idle scene before shutdown.

See [rentals](BOAT.md) before adding a paid machine.
