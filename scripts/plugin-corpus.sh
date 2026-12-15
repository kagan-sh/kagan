#!/bin/sh
# Runs `kg plugin check` for each plugin root in an isolated app.
# Roots come from the plugin list (`kg plugin list --json`, read without starting an app)
# or from the given paths.
set -eu

start=$PWD
cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"
root=$PWD
kg=${KG_BIN:-target/debug/kg}
case $kg in
/*) ;;
*) kg=$root/$kg ;;
esac
if [ ! -x "$kg" ]; then
  echo "plugin-corpus: $kg is missing or not executable; build it with: cargo build -p kg --locked" >&2
  exit 1
fi

tmp=$(mktemp -d) || {
  echo "plugin-corpus: cannot make a temp folder" >&2
  exit 1
}
chmod 700 "$tmp"
roots=$tmp/roots
app=
cleanup() {
  if [ -n "$app" ]; then
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
  fi
  rm -rf -- "$tmp"
}
trap cleanup EXIT INT TERM

if [ $# -gt 0 ]; then
  : >"$roots"
  for path in "$@"; do
    case $path in
    /*) ;;
    *) path=$start/$path ;;
    esac
    printf '%s\n' "$path" >>"$roots"
  done
else
  if ! list=$(KG_NO_START=1 "$kg" plugin list --json 2>"$tmp/list.err"); then
    echo "plugin-corpus: cannot read the plugin list; pass plugin paths or point at a running app" >&2
    cat "$tmp/list.err" >&2
    exit 1
  fi
  if ! printf '%s\n' "$list" | python3 -c '
import json
import sys

data = json.load(sys.stdin)
if isinstance(data, dict):
    plugins = data.get("plugins")
elif isinstance(data, list):
    plugins = data
else:
    plugins = None
if not isinstance(plugins, list):
    error = data.get("error") if isinstance(data, dict) else None
    if error:
        print("plugin-corpus: " + str(error.get("message", error)), file=sys.stderr)
    else:
        print("plugin-corpus: the plugin list is not a list", file=sys.stderr)
    sys.exit(1)
for plugin in plugins:
    if isinstance(plugin, dict) and plugin.get("root"):
        print(plugin["root"])
' >"$roots"; then
    exit 1
  fi
fi

KG_DATA_DIR=$tmp/data
KG_SOCKET=$tmp/kg.sock
KG_NO_START=1
export KG_DATA_DIR KG_SOCKET KG_NO_START
unset KG_THREAD_ID KG_PROJECT_ID KG_ENVIRONMENT_ID KG_CLI

"$kg" --headless >"$tmp/app.log" 2>&1 &
app=$!

i=0
while [ ! -S "$KG_SOCKET" ]; do
  if ! kill -0 "$app" 2>/dev/null; then
    echo "plugin-corpus: kg exited before it made a socket" >&2
    tail -40 "$tmp/app.log" >&2
    exit 1
  fi
  [ "$i" -lt 30 ] || {
    echo "plugin-corpus: kg made no socket within 30s" >&2
    tail -40 "$tmp/app.log" >&2
    exit 1
  }
  i=$((i + 1))
  sleep 1
done

failed=0
count=0
while IFS= read -r path; do
  [ -n "$path" ] || continue
  count=$((count + 1))
  if "$kg" plugin check "$path" >"$tmp/check.out" 2>"$tmp/check.err"; then
    printf 'pass  %s\n' "$path"
  else
    failed=$((failed + 1))
    printf 'FAIL  %s\n' "$path"
    if [ -s "$tmp/check.err" ]; then
      sed 's/^/      /' "$tmp/check.err"
    elif [ -s "$tmp/check.out" ]; then
      sed 's/^/      /' "$tmp/check.out"
    fi
  fi
done <"$roots"

if [ "$count" -eq 0 ]; then
  echo "plugin-corpus: no plugin roots"
fi
if [ "$failed" -gt 0 ]; then
  exit 1
fi
