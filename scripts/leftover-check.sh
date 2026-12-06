#!/bin/sh
# Refuse an experiment left in the tree: a comment marked TEMP, TEMPORARY, HACK or XXX,
# or a workflow cache that saves from every branch.
set -eu

found=$(git grep -n -E '(#|//) *(TEMP|TEMPORARY|HACK|XXX)([^A-Za-z]|$)' -- ':!*.md' ':!scripts/leftover-check.sh' || true)
saves=$(git grep -n 'save-if: true' -- .github || true)
if [ -n "$found$saves" ]; then
  echo "leftover-check: remove the experiment before pushing:" >&2
  printf '%s\n' "$found" "$saves" | sed '/^$/d' >&2
  exit 1
fi
echo "leftover-check: no experiment markers"
