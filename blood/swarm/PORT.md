# Swarm batches

Register subject() alongside captain and chief. Use handle(work) with the default directory or run(db, dir, work, now) on a worker connection. Provide ftll.swarm.Contributions around ftll.construct.run. This restores Drive copies, reconciles interrupted decisions, adds the three snapshots to hub updates and routes the chief's queue entries, answers and return briefs. Account alerts join these entries. Provide WithQueue in place of Contributions alongside an ExtraQueue layer in the CLI for tools, issue cleanup and Autopilot entries and answers. The listener schedules the swarm job.

- mod.rs maps to subject.blood, batch.blood and settle.blood. Launch validation, recent snapshots, cancellation and reports.
- plan.rs maps to schedule.blood, plan.blood and settle.blood. Capacity includes starting, running and waiting items. A sent create stays in swarm_sent until its reply has been recorded, including after cancellation. The construct outbox carries satellite requests.
- tool.rs maps to tool.blood. Route verified threads through tool_at and authorized paired clients through outside_tool_at.

Recovery test closes and reopens a real database with two outstanding creates, cancels, replays and retires a late reply. A second run retries a transport failure under the same request and checks that an attached repository worker cannot inherit crew access. The construct owns the outbox pump and mirrors.

Checked with a real local satellite and a scripted OpenCode server using MCP. Killed ftll up after two worker prompts in a three-item batch with a parallel limit of two. The third item stayed queued while the first two recovered. All three settled and the captain received one batch_settled event. This used one machine.
