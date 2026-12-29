# Timed desktop scenes

Use the [desktop scene dispatcher](../ui/scene_feed.blood) to find an
interaction and its schedule. For example, run the desktop binary with
`--scene motion-reading` for playback. Add `--light --snap out.png --at-ms 7300`
to capture the final reading step. Run in a disposable home as described
in the [checks guide](../../docs/CHECKS.md).

A capture applies all events up to the requested time in order. It samples
the resulting layout without reconstructing spring velocities. Consecutive
frames can look identical when an acknowledgement arrives after the work
disappears. Check frame pacing in a running window.

For a short sequence, capture `motion-boat` at 1500, 2500 and 2700 ms. The
Stop confirmation opens at 2000 ms and closes at 2700 ms. The scene uses
sample data and sends no stop request. See the [machine schedules](../ui/machines_motion.blood)
for the other steps.
