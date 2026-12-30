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

wait_value() {
  id=$1
  value=$2
  what=$3
  i=0
  while :; do
    if "$binary" ui snapshot --json >"$tmp/scene-snapshot.json" 2>/dev/null &&
      "$py" -c '
import json
import sys

elements = json.load(open(sys.argv[1], encoding="utf-8"))["ui"]["elements"]
wanted = f"Name(\"{sys.argv[2]}\")"
sys.exit(0 if any(e["id"] == wanted and e.get("value") == sys.argv[3] for e in elements) else 1)
' "$tmp/scene-snapshot.json" "$id" "$value"; then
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

# Native webviews (Browser pages, prototype frames) are outside the GPUI scene, so offscreen
# captures cannot prove their pixels; name that skip and count it for the final summary.
wait_pixels() {
  echo "smoke: SKIPPED: $1 pixels were not proven: offscreen screenshots render only the GPUI scene and omit native webviews (webview pixel capture is tracked separately)" >&2
  [ -z "${SMOKE_SKIPPED_FILE:-}" ] || printf '%s\n' "$1" >>"$SMOKE_SKIPPED_FILE"
}

failure_context() {
  step=${1:-"scene exited non-zero"}
  file=$tmp/failure-context.md
  mkdir -p "$tmp" 2>/dev/null || true
  {
    printf '# Failure context\n\n## Failing step\n\n%s\n\n## Last kg ui snapshot\n\n' "$step"
    if "$binary" ui snapshot --json >"$tmp/failure-snapshot.json" 2>"$tmp/failure-snapshot.err"; then
      cat "$tmp/failure-snapshot.json"
    elif [ -f "$tmp/scene-snapshot.json" ]; then
      cat "$tmp/scene-snapshot.json"
    else
      printf '(unavailable: %s)\n' "$(tr '\n' ' ' <"$tmp/failure-snapshot.err" 2>/dev/null || true)"
    fi
    printf '\n## kg browser console\n\n'
    browser_thread=${thread:-${KG_THREAD_ID:-}}
    if [ -n "$browser_thread" ]; then
      if KG_THREAD_ID=$browser_thread "$binary" --json browser console >"$tmp/failure-console.txt" 2>"$tmp/failure-console.err"; then
        cat "$tmp/failure-console.txt"
      else
        printf '(unavailable: %s)\n' "$(tr '\n' ' ' <"$tmp/failure-console.err" 2>/dev/null || true)"
      fi
    else
      printf '(no browser thread recorded)\n'
    fi
    printf '\n## Screenshots\n\n'
    shots=0
    for shot in "$tmp"/*.png; do
      [ -f "$shot" ] || continue
      printf -- '- %s\n' "$shot"
      shots=1
    done
    [ "$shots" -ne 0 ] || printf '(none)\n'
    printf '\n## App log\n\n'
    app_log=${log:-$tmp/app.log}
    if [ -f "$app_log" ]; then tail -80 "$app_log"; else printf '(none)\n'; fi
    printf '\n## HTTP log\n\n'
    http_logs=0
    for http_log in "$tmp"/http.log "$tmp"/*/http.log; do
      [ -f "$http_log" ] || continue
      printf '### %s\n' "$http_log"
      tail -40 "$http_log"
      http_logs=1
    done
    [ "$http_logs" -ne 0 ] || printf '(none)\n'
  } >"$file" 2>/dev/null || true
  printf 'smoke: failure context %s\n' "$file" >&2
}

trap 'status=$?; [ "$status" -eq 0 ] || failure_context "scene exited with status $status"' EXIT
