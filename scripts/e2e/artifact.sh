#!/usr/bin/env bash
# A swarm's artifacts for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`, on the coordinator's gateway (BYOK). A thread of a project whose swarm is on
# publishes a Markdown artifact with `ftll_project_artifact`, then writes a file in its checkout
# and publishes it as version 2 by `path` (the satellite uploads it); version 1 stays readable.
# Needs ~/.ftll-coord/secrets/e2e-gateway.env; without it the run says the gateway run is owed.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_artifact:: -- --ignored --nocapture
