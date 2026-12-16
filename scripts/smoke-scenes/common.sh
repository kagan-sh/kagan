# Shared helpers for the smoke scenes; every scene gets the isolated app's binary and temp folder.
set -eu

binary=$1
tmp=$2
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
py=$(command -v python3 || command -v python || true)
[ -n "$py" ] || {
  echo "smoke: python3 is needed for --scene" >&2
  exit 1
}

json_get() {
  "$py" -c '
import json
import sys

value = json.load(sys.stdin)
for key in sys.argv[1].split("."):
    value = value[int(key)] if isinstance(value, list) else value[key]
print(value)
' "$1"
}

wait_snapshot_any() {
  what=$1
  shift
  i=0
  while :; do
    if "$binary" ui snapshot --json >"$tmp/scene-snapshot.json" 2>/dev/null; then
      for pattern in "$@"; do
        if grep -Fq -- "$pattern" "$tmp/scene-snapshot.json"; then
          return 0
        fi
      done
    fi
    [ "$i" -lt 40 ] || {
      echo "smoke: scene never showed $what" >&2
      exit 1
    }
    i=$((i + 1))
    sleep 0.25
  done
}

wait_snapshot() {
  wait_snapshot_any "$1" "$2"
}

wait_label() {
  id=$1
  label=$2
  what=$3
  i=0
  while :; do
    if "$binary" ui snapshot --json >"$tmp/scene-snapshot.json" 2>/dev/null &&
      "$py" -c '
import json
import sys

elements = json.load(open(sys.argv[1], encoding="utf-8"))["ui"]["elements"]
wanted = f"Name(\"{sys.argv[2]}\")"
sys.exit(0 if any(e["id"] == wanted and e.get("label") == sys.argv[3] for e in elements) else 1)
' "$tmp/scene-snapshot.json" "$id" "$label"; then
      return 0
    fi
    [ "$i" -lt 40 ] || {
      echo "smoke: scene never showed $what" >&2
      exit 1
    }
    i=$((i + 1))
    sleep 0.25
  done
}

require_snapshot() {
  what=$1
  shift
  for pattern in "$@"; do
    grep -Fq -- "$pattern" "$tmp/scene-snapshot.json" || {
      echo "smoke: scene snapshot is missing $what: $pattern" >&2
      exit 1
    }
  done
}

show_thread() {
  wait_snapshot "the thread row" "thread-$1"
  "$binary" ui click "thread-$1" >/dev/null
}
