# Canvas gallery

Each example starts with a commented conversation. The remaining lines
are the [canvas document](../../GENERATIVE-CANVAS.md). Token counts exclude comments.

| File | The decision | Shape | Tokens |
| --- | --- | --- | --- |
| [01-rollout-reset](01-rollout-reset.canvas) | Resume a reset rollout or keep the wait | rim, `compare`, `waiting` | 180 |
| [02-rebalance-swarm](02-rebalance-swarm.canvas) | How many threads to move off a pinned machine | strand `whatif`, `deadline` | 185 |
| [03-review-queue](03-review-queue.canvas) | Review a PR yourself or send the review swarm first | slabs, `compare` | 198 |
| [04-build-hosts](04-build-hosts.canvas) | Install a toolchain on a second build host | `define` dials, `compare` | 218 |
| [05-thread-move](05-thread-move.canvas) | Move a thread off a closing laptop, or pause it | strand, `compare` | 200 |
| [06-usage-spend](06-usage-spend.canvas) | Cap a swarm that will cross today's budget | dial, spark, `deadline` | 188 |
| [07-security-approval](07-security-approval.canvas) | A swarm asks to force-push | commit line and dots, one-way `option` | 289 |
| [08-idle](08-idle.canvas) | Nothing to decide | grains, `calm` | 112 |
| [09-today](09-today.canvas) | The seeded Today: the next decision in focus | `waiting`, `decided` | 115 |
| [10-swarm-tree](10-swarm-tree.canvas) | Ship the ready part of a swarm's work | graph, `compare` | 200 |
| [11-machine-offline](11-machine-offline.canvas) | A machine dropped with threads on it | panel, strand, `deadline` | 247 |
| [12-flaky-check](12-flaky-check.canvas) | Rerun, quarantine or merge past a flaky check | timeline, three-way `compare`, a waiting tag | 227 |
| [13-quiet-hours](13-quiet-hours.canvas) | When quiet hours end | dial, `whatif` | 148 |
| [14-disk-pressure](14-disk-pressure.canvas) | What to clear on a nearly full disk | slabs, `compare`, `deadline` | 192 |
| [15-release-order](15-release-order.canvas) | Ship Mobile before Desktop | labels `whatif` | 194 |
| [16-fleet](16-fleet.canvas) | Nothing to decide, and what would change that | `define`, metrics, `calm` | 223 |

The median is 196 tokens; the longest is 289.
