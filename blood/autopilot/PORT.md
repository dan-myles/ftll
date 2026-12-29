# Autopilot

- mod.rs → model.blood and control.blood. Register after chief. Provide Mirrors(dir) for Host. Route agent calls through tool_at using the authenticated thread. In particular, never route an agent On through the owner RPC. Idle and exclusive checks read local mirrors.
- delivery.rs, watch.rs and ledger.rs → watch.blood and work.blood. Run recover once at startup before a single serialized driver calls tick. Host selection must never redirect to a new checkout.
- work.rs → work.blood. The satellite adapter must transfer the candidate before Check. Remote.publish must compare the expected head and base, enforce ancestry, use a git lease, and confirm the exact candidate. Remote.merge must enforce the expected head without admin bypass. All remote operations run outside transactions.
- candidate.rs → work.blood checks scope, paths, diff and size. Remote.prepare must supply verified parent, isolated object, complete changes and stats. Large or workflow candidates currently stop.
- decisions.rs → control.blood and decision.blood persist questions and handle opt-in, hold and recheck. Missing review previews and one-use grants.
- observe.rs → observe.blood validates GitHub GraphQL and comparison replies, complete pages, provider-specific required checks, review conflicts and protected merge policy. Missing live GitHub transport, git index construction, review markers, replies and resolution, post-push checkout update, host registration, and full recovery of non-push mutations. Uncertain work stops for a person. No production push path is wired yet.
