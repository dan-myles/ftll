#!/bin/sh
# Rebuild the app icon along with the Paper artwork.
set -eu
cd "$(dirname "$0")/.."
exec python3 scripts/brand.py
