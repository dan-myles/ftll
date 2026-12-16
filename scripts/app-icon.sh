#!/bin/sh
# Rebuild the native app and Beta icon sets along with the Paper artwork.
set -eu
cd "$(dirname "$0")/.."
exec python3 scripts/brand.py
