#!/bin/sh
# A local python3 -m http.server page opened in the Browser tab.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

site=$tmp/scene-browser/site
project_dir=$tmp/scene-browser/project
mkdir -p "$site" "$project_dir"
cat >"$site/index.html" <<'EOF'
<!doctype html>
<title>Browser scene</title>
<style>
  html, body { margin: 0; background: #ff0080; color: #fff; font: 16px sans-serif; }
  main { padding: 24px; }
</style>
<main><h1>Browser scene</h1><p>Local page served by python3 -m http.server.</p></main>
EOF
# Fixed so a single-scene run and a combined run capture the same address.
port=47831
"$py" -m http.server "$port" --bind 127.0.0.1 --directory "$site" >"$tmp/scene-browser/http.log" 2>&1 &
http=$!
cleanup() {
  status=$?
  kill "$http" 2>/dev/null || true
  [ "$status" -eq 0 ] || failure_context "browser scene exited with status $status"
}
trap cleanup EXIT

i=0
while ! "$py" -c '
import socket
import sys

s = socket.socket()
s.settimeout(0.2)
sys.exit(0 if s.connect_ex(("127.0.0.1", int(sys.argv[1]))) == 0 else 1)
' "$port"; do
  kill -0 "$http" 2>/dev/null || {
    echo "smoke: browser scene: http.server could not listen on 127.0.0.1:$port" >&2
    exit 1
  }
  [ "$i" -lt 20 ] || {
    echo "smoke: browser scene: http.server did not listen on 127.0.0.1:$port" >&2
    exit 1
  }
  i=$((i + 1))
  sleep 0.25
done

project=$("$binary" --json project add "$project_dir" | json_get project.id)
thread=$("$binary" --json thread run --project-id "$project" --program "sleep 100000" \
  --environment project-default --title "Browser page" | json_get thread.id)
show_thread "$thread"
title=$("$binary" --json browser open "http://127.0.0.1:$port/" "$thread" | json_get browser.title)
[ "$title" = "Browser scene" ] || {
  echo "smoke: the browser page title is '$title', not 'Browser scene'" >&2
  exit 1
}
wait_snapshot "the Browser tab" "right-tab-browser"
wait_snapshot "the Browser page" "browser-page"
require_snapshot "the loaded page" "browser-take-back" "browser-page"
wait_pixels "the browser page"
