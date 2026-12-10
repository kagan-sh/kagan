#!/bin/sh
# The notices name the Cargo.lock they were made from, so a lock change without
# sh scripts/third-party-notices.sh fails here instead of in a CI test.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

lock=$(shasum -a 256 Cargo.lock | awk '{ print $1 }')
if ! grep -qx "cargo-lock $lock" assets/THIRD-PARTY-NOTICES.txt; then
  echo "notices-check: assets/THIRD-PARTY-NOTICES.txt was made from another Cargo.lock; run sh scripts/third-party-notices.sh" >&2
  exit 1
fi
echo "notices-check: the notices match Cargo.lock"
