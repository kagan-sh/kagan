#!/bin/sh
# Runs `kg plugin check` for each plugin root in an isolated app.
# Roots come from the installed plugin records in the data folder or from the given paths.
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

source_data=${KG_DATA_DIR:-}
if [ -z "$source_data" ]; then
  if [ -n "${HOME:-}" ]; then
    source_data=$HOME/.kagan
  elif [ -n "${USERPROFILE:-}" ]; then
    source_data=$USERPROFILE/.kagan
  fi
fi

KG_DATA_DIR=$tmp/data
KG_SOCKET=$tmp/kg.sock
KG_NO_START=1
export KG_DATA_DIR KG_SOCKET KG_NO_START
unset KG_THREAD_ID KG_PROJECT_ID KG_ENVIRONMENT_ID KG_CLI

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
  if [ -z "$source_data" ]; then
    echo "plugin-corpus: cannot find the plugin records; pass plugin paths" >&2
    exit 1
  fi
  database=$source_data/kagan.sqlite3
  if ! python3 - "$database" >"$roots" <<'PY'
import pathlib
import sqlite3
import sys
import urllib.parse

path = pathlib.Path(sys.argv[1])
if not path.is_file():
    print(f"plugin-corpus: no plugin records at {path}", file=sys.stderr)
    sys.exit(1)
uri = "file:" + urllib.parse.quote(str(path), safe="/") + "?mode=ro"
try:
    connection = sqlite3.connect(uri, uri=True)
    rows = connection.execute("SELECT root FROM plugins ORDER BY id").fetchall()
except sqlite3.Error as error:
    print(f"plugin-corpus: cannot read plugin records from {path}: {error}", file=sys.stderr)
    sys.exit(1)
for (root,) in rows:
    print(root)
PY
  then
    exit 1
  fi
fi

if [ ! -s "$roots" ]; then
  echo "plugin-corpus: no plugin roots" >&2
  exit 1
fi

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
  echo "plugin-corpus: no plugin roots" >&2
  exit 1
fi
if [ "$failed" -gt 0 ]; then
  exit 1
fi
