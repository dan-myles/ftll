#!/usr/bin/env bash
# Two readings from the same provider, no credentials or provider requests.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -q -p ftll-cli -p ftll-desktop
run=$(mktemp -d "${TMPDIR:-/tmp}/ftll-onboarding-usage.XXXXXX")
trap 'rm -rf "$run"' EXIT
mkdir "$run/home"
cat > "$run/choose.json" <<'JSON'
[
  {"t":0.2, "type":"move", "key":"ob-usage-work"},
  {"t":0.7, "type":"mark", "name":"choose"},
  {"t":0.9, "type":"click", "key":"ob-add-account"},
  {"t":1.5, "type":"mark", "name":"more"}
]
JSON
HOME="$run/home" FTLL_DATA_DIR="$run/data" FTLL_CONFIG_DIR="$run/config" FTLL_KEYCHAIN=file \
  "${CARGO_TARGET_DIR:-target}/debug/ftll-desktop" --scene ob-account-usage --theme dark \
  --script "$run/choose.json" --size 1350x900 --tree "$run/tree.json" --tree-at mark:choose \
  --snap "$run/more.png" --at mark:more
python3 - "$run" <<'PY'
import json
from pathlib import Path
import sys

for name, adding in [("tree.0.json", False), ("tree.json", True)]:
    tree = json.loads((Path(sys.argv[1]) / name).read_text())
    rows = {e.get("key"): e for e in tree["elements"] if not e.get("exiting")}
    assert rows["ob-usage-work"]["text"].startswith("Limit reached · Resets in ")
    assert rows["ob-usage-personal"]["text"] == "Near limit · 86% used"
    assert ("account-provider-openai" in rows) == adding
    for account in ["work", "personal"]:
        assert rows["ob-usage-" + account]["textSize"][1] <= 19
        assert "ob-manage-" + account in rows
print("Work and Personal kept separate readings on one line before and after Add another account.")
PY
if [[ -n ${FTLL_KEEP_UI_RUN:-} ]]; then
  mkdir -p "$FTLL_KEEP_UI_RUN"
  cp "$run/more.png" "$FTLL_KEEP_UI_RUN/"
fi
