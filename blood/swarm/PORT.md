# Swarm batches

Register subject() alongside captain and chief. Use handle(work) with the default directory or run(db, dir, work, now) on a worker connection. Run the swarm job repeatedly and use fleet(db, dir, hubs, now) to add all three snapshots to hub updates.

- mod.rs maps to subject.blood, batch.blood and settle.blood. Launch validation, recent snapshots, cancellation and reports.
- plan.rs maps to schedule.blood, plan.blood and settle.blood. Capacity includes starting, running and waiting items. A sent create stays in swarm_sent until its reply has been recorded, including after cancellation. The construct outbox carries satellite requests.
- tool.rs maps to tool.blood. Route verified callers through tool_at.

Recovery test closes and reopens a real database with two outstanding creates, cancels, replays and retires a late reply. A second run retries a transport failure under the same request and checks that an attached repository worker cannot inherit crew access. Live satellite verification remains. The host needs to pump the outbox and keep mirrors current.
