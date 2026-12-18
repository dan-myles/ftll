# Canvas gallery

Example canvases in the language of [GENERATIVE-CANVAS.md](../../GENERATIVE-CANVAS.md) §3, one
real FTLL situation each. Iris never loads these; they check the parser and give snaps.
Iris's skill, with four of these inline, is
[`ftll-commander/src/canvas/skill.md`](../../../native/crates/ftll-commander/src/canvas/skill.md)
(2,172 tokens).

Each file starts with `#` comments: what the person asked and what Iris answered in the chat.
Everything after that is the canvas block. Tokens are counted with `o200k_base` and leave out the
comments.

| File | Situation | Figure | Tokens |
| --- | --- | --- | --- |
| [01-rollout-reset](01-rollout-reset.canvas) | A failed checkout reset a rollout | rim timeline, strands | 211 |
| [02-rebalance-swarm](02-rebalance-swarm.canvas) | Spread a swarm across machines, then a follow-up | strands, `->` patch | 240 |
| [03-review-queue](03-review-queue.canvas) | Which PR to review first | slabs, lifted | 168 |
| [04-build-hosts](04-build-hosts.canvas) | iOS builds queue on the one Xcode host | `define`, dials | 195 |
| [05-thread-move](05-thread-move.canvas) | A thread moves from the laptop to atlas | strand between nodes | 170 |
| [06-usage-spend](06-usage-spend.canvas) | Usage and spend against today's budget | dial, spark | 169 |
| [07-security-approval](07-security-approval.canvas) | A swarm asks to force-push | commit line, ghost | 226 |
| [08-idle](08-idle.canvas) | An idle Construct | grains orbit | 133 |
| [09-today](09-today.canvas) | The seeded Today | strand, metrics | 106 |
| [10-swarm-tree](10-swarm-tree.canvas) | Why a swarm hasn't shipped | graph | 151 |
| [11-machine-offline](11-machine-offline.canvas) | A machine went offline with threads on it | panel, strand | 190 |
| [12-flaky-check](12-flaky-check.canvas) | Broken or flaky CI | bar chart | 149 |
| [13-quiet-hours](13-quiet-hours.canvas) | Setting quiet hours | two dials | 118 |
| [14-disk-pressure](14-disk-pressure.canvas) | A machine's disk is nearly full | slabs, lifted | 145 |
| [15-release-order](15-release-order.canvas) | Ship Mobile before Desktop | labels moved with `->` | 164 |
| [16-fleet](16-fleet.canvas) | Fleet overview | `define`, metrics, strands | 214 |

The median is 169 tokens; the longest is 240.
