#!/bin/sh
# The notices name the Cargo.lock they were made from, so a lock change without
# sh scripts/third-party-notices.sh fails here instead of in a CI test.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

# macOS and Linux ship shasum; a machine without it hashes with sha256sum.
sha256() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    sha256sum "$1" | awk '{ print $1 }'
  fi
}

lock=$(sha256 Cargo.lock)
if ! grep -qx "cargo-lock $lock" assets/THIRD-PARTY-NOTICES.txt; then
  echo "notices-check: assets/THIRD-PARTY-NOTICES.txt was made from another Cargo.lock; run sh scripts/third-party-notices.sh" >&2
  exit 1
fi
echo "notices-check: the notices match Cargo.lock"
