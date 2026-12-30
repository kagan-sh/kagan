#!/bin/sh
# Opens the Browser, loads a local page, drives it, and closes the tab.
# Linux with no display re-execs under Xvfb. Every platform must capture the
# window: the page's color is read from the capture while the tab is open.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

os=$(uname -s)
case $os in
Linux)
  if [ -z "${DISPLAY:-}" ]; then
    # Xvfb has no DRI3 device. WebKitGTK's GPU process then never issues the request.
    LIBGL_ALWAYS_SOFTWARE=1
    WEBKIT_DISABLE_COMPOSITING_MODE=1
    export LIBGL_ALWAYS_SOFTWARE WEBKIT_DISABLE_COMPOSITING_MODE
    exec xvfb-run -a -s "-screen 0 1280x800x24" sh "$0" "$@"
  fi
  ;;
Darwin | MINGW* | MSYS* | CYGWIN*) ;;
*)
  echo "browser: skipped on $os"
  exit 0
  ;;
esac

# Ubuntu blocks the user namespaces WebKit's sandbox needs, so the page never starts.
if [ "$os" = Linux ] &&
  [ -r /proc/sys/kernel/apparmor_restrict_unprivileged_userns ] &&
  [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns)" != 0 ]; then
  sudo -n sysctl -w kernel.apparmor_restrict_unprivileged_userns=0 ||
    echo "browser: could not allow user namespaces; WebKit's sandbox may not start" >&2
fi

binary=${1:-}
if [ -z "$binary" ]; then
  if [ -x target/debug/kg.exe ]; then
    binary=target/debug/kg.exe
  else
    binary=target/debug/kg
  fi
fi
if [ ! -x "$binary" ]; then
  echo "browser: building $binary" >&2
  cargo build -p kg --locked
fi

py=$(command -v python3 || command -v python || true)
[ -n "$py" ] || {
  echo "browser: python is not installed" >&2
  exit 1
}

tmp=$(mktemp -d)
page=$tmp/page
mkdir -p "$page" "$tmp/proj"

# A chat needs an agent, and `--link acp` starts only a known agent's command, so a stand-in named
# `opencode` goes first on PATH and replays its script from scripts/acp-standin.py.
shim=$tmp/bin
mkdir -p "$shim"
if command -v cygpath >/dev/null 2>&1; then
  win_py=$(cygpath -w "$py")
  win_standin=$(cygpath -w "$PWD/scripts/acp-standin.py")
  printf '@echo off\r\n"%s" "%s" %%*\r\n' "$win_py" "$win_standin" >"$shim/opencode.cmd"
else
  printf '#!/bin/sh\nexec "%s" "%s" "$@"\n' "$py" "$PWD/scripts/acp-standin.py" >"$shim/opencode"
  chmod +x "$shim/opencode"
fi
PATH=$shim:$PATH
export PATH
token=$("$py" -c 'import secrets; print(secrets.token_hex(6))')
cat >"$page/index.html" <<EOF
<!doctype html>
<title>not-loaded</title>
<style>
  html, body { margin: 0; background: #ff0080; }
</style>
<p id="out">not loaded</p>
<label>Name <input id="name"></label>
<button type="button" id="go">Mark</button>
<input type="file" aria-label="Upload">
<script>
var token = "$token";
document.title = "kagan-browser-page-" + token;
document.getElementById("out").textContent = "kagan browser page " + token;
fetch("/token", { method: "POST", body: token });
document.getElementById("go").addEventListener("click", function () {
  alert("stay");
  var name = document.getElementById("name").value;
  document.getElementById("out").textContent = "marked " + name;
});
</script>
EOF
cat >"$tmp/serve.py" <<'PY'
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

page = open(sys.argv[1], "rb").read()
kept = sys.argv[2]


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        with open(kept, "a", encoding="utf-8") as out:
            out.write(body.decode("utf-8", "replace") + "\n")
        self.send_response(204)
        self.end_headers()


# One thread per connection: a page that opens a second one, or leaves one idle, must not hold
# back the request the run waits for.
ThreadingHTTPServer(("127.0.0.1", int(sys.argv[3])), Handler).serve_forever()
PY
port=$("$py" -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')
"$py" "$tmp/serve.py" "$page/index.html" "$tmp/tokens" "$port" >"$tmp/http.log" 2>&1 &
http=$!

# Windows names the pipe from the data directory. A unix path in KG_SOCKET is not a pipe name.
KG_DATA_DIR=$tmp/data
if command -v cygpath >/dev/null 2>&1; then
  KG_DATA_DIR=$(cygpath -w "$tmp/data")
else
  KG_SOCKET=$tmp/kg.sock
  export KG_SOCKET
fi
KG_NO_START=1
export KG_DATA_DIR KG_NO_START
log=$tmp/app.log
snapshot=$tmp/snapshot.json
app=
color=ff0080

alive() {
  if ps -p "$app" -o stat= >/dev/null 2>&1; then
    state=$(ps -p "$app" -o stat= 2>/dev/null | tr -d '[:space:]')
    [ -n "$state" ] || return 1
    case $state in
    Z*) return 1 ;;
    esac
    return 0
  fi
  kill -0 "$app" 2>/dev/null
}

cleanup() {
  if [ -n "$app" ] && alive; then
    "$binary" window quit >/dev/null 2>&1 || true
    sleep 1
    kill "$app" 2>/dev/null || true
  fi
  kill "$http" 2>/dev/null || true
}
trap cleanup EXIT

failure_context() {
  step=${1:-"browser check failed"}
  file=$tmp/failure-context.md
  {
    printf '# Failure context\n\n## Failing step\n\n%s\n\n## Last kg ui snapshot\n\n' "$step"
    if "$binary" ui snapshot --json >"$tmp/failure-snapshot.json" 2>"$tmp/failure-snapshot.err"; then
      cat "$tmp/failure-snapshot.json"
    elif [ -f "$snapshot" ]; then
      cat "$snapshot"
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
    if [ -f "$log" ]; then tail -80 "$log"; else printf '(none)\n'; fi
    printf '\n## HTTP log\n\n'
    if [ -f "$tmp/http.log" ]; then tail -40 "$tmp/http.log"; else printf '(none)\n'; fi
  } >"$file" 2>/dev/null || true
  printf 'browser: failure context %s\n' "$file" >&2
}

fail() {
  echo "browser: $1" >&2
  failure_context "$1"
  echo "browser: kept $tmp" >&2
  if [ -f "$log" ]; then
    tail -40 "$log" >&2
  fi
  if [ -f "$tmp/http.log" ]; then
    echo "browser: page server:" >&2
    tail -20 "$tmp/http.log" >&2 || true
  fi
  if [ -f "$snapshot" ]; then
    echo "browser: snapshot:" >&2
    tail -c 4000 "$snapshot" >&2 || true
    echo >&2
  fi
  exit 1
}

# `kg ui screenshot` has no Linux window capture, so an Xvfb run reads the
# virtual display instead. Both capture outside the person's screen.
shoot() {
  if [ "$os" = Linux ]; then
    command -v import >/dev/null || fail "ImageMagick is needed to capture the display"
    import -window root "$1" 2>"$tmp/capture.err"
  else
    "$binary" ui screenshot "$1" --json >"$tmp/capture.json" 2>"$tmp/capture.err"
  fi
}

paint() {
  goal=$1
  what=${2:-page}
  i=0
  captured=0
  count=0
  while :; do
    alive || fail "the app exited during the capture"
    if shoot "$tmp/page.png"; then
      count=$("$py" scripts/browser-pixels.py "$tmp/page.png" "$color") ||
        fail "could not read the capture"
      captured=1
      if [ "$goal" = present ] && [ "$count" -ge 200 ]; then
        return 0
      fi
      if [ "$goal" = gone ] && [ "$count" -le 40 ]; then
        return 0
      fi
    fi
    if [ "$i" -ge 15 ]; then
      [ "$captured" -eq 1 ] ||
        fail "could not capture the window: $(cat "$tmp/capture.err" 2>/dev/null || true)"
      if [ "$goal" = present ]; then
        fail "the $what did not paint ($count pixels of its color)"
      fi
      fail "the $what stayed on screen after its tab closed ($count pixels of its color)"
    fi
    i=$((i + 1))
    sleep 1
  done
}

"$binary" --headless >"$log" 2>&1 &
app=$!

i=0
while ! "$binary" status >/dev/null 2>&1; do
  alive || fail "the app exited before it listened"
  [ "$i" -lt 40 ] || fail "the app did not listen within 40s"
  i=$((i + 1))
  sleep 1
done

"$binary" open >/dev/null || fail "kg open failed"

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq 'sidebar-new-thread' "$snapshot"; then
    break
  fi
  alive || fail "the app exited before the window opened"
  [ "$i" -lt 20 ] || fail "the window never showed New thread"
  i=$((i + 1))
  sleep 1
done

added=$("$binary" --json project add "$tmp/proj") || fail "project add failed"
project=$(printf '%s' "$added" | "$py" -c 'import json,sys; print(json.load(sys.stdin)["project"]["id"])')
# Git's true.exe lives under "Program Files", and the program line splits on that space.
program=/usr/bin/true
case $os in
MINGW* | MSYS* | CYGWIN*) program="cmd /c exit 0" ;;
esac
ran=$("$binary" --json thread run --project-id "$project" --program "$program" --environment project-default) ||
  fail "thread run failed"
thread=$(printf '%s' "$ran" | "$py" -c 'import json,sys; print(json.load(sys.stdin)["thread"]["id"])')

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq "thread-$thread" "$snapshot"; then
    break
  fi
  alive || fail "the app exited before the thread appeared"
  [ "$i" -lt 20 ] || fail "the new thread never appeared"
  i=$((i + 1))
  sleep 1
done
"$binary" ui click "thread-$thread" >/dev/null || fail "could not show the thread"

# A narrow screen hides the right column. Open it over the center once.
i=0
opened=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq 'right-tab-add' "$snapshot"; then
    break
  fi
  alive || fail "the app exited before the sidebar opened"
  if [ "$opened" -eq 0 ] && [ "$i" -ge 2 ]; then
    "$binary" ui click right-sidebar-toggle >/dev/null 2>&1 || true
    opened=1
  fi
  [ "$i" -lt 20 ] || fail "the right sidebar never showed its add menu"
  i=$((i + 1))
  sleep 1
done

"$binary" ui click right-tab-add >/dev/null || fail "could not open the add menu"
"$binary" ui click right-add-browser >/dev/null || fail "could not open the Browser"

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq 'Type an address and press Enter.' "$snapshot"; then
    break
  fi
  alive || fail "the app exited while opening the Browser"
  [ "$i" -lt 10 ] || fail "the Browser did not ask for an address"
  i=$((i + 1))
  sleep 1
done

"$binary" ui type "http://127.0.0.1:${port}/" >/dev/null || fail "could not type the address"
"$binary" ui key enter >/dev/null || fail "could not submit the address"

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null; then
    if grep -Fq 'could not open' "$snapshot" || grep -Fq 'needs an X11 window' "$snapshot"; then
      fail "the page did not open"
    fi
    if ! grep -Fq 'Type an address and press Enter.' "$snapshot"; then
      break
    fi
  fi
  alive || fail "the app exited while opening the page"
  [ "$i" -lt 20 ] || fail "the address hint stayed, so no page was created"
  i=$((i + 1))
  sleep 1
done

i=0
while :; do
  if grep -Fq 'GET /' "$tmp/http.log"; then
    break
  fi
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null; then
    if grep -Fq 'could not open' "$snapshot" || grep -Fq 'needs an X11 window' "$snapshot"; then
      fail "the page did not load"
    fi
    if ! grep -Fq 'right-tab-browser' "$snapshot"; then
      fail "the Browser tab closed before the page loaded"
    fi
  fi
  alive || fail "the app exited while the page was loading"
  [ "$i" -lt 30 ] || fail "the local page was never requested"
  i=$((i + 1))
  sleep 1
done

if KG_THREAD_ID=$thread "$binary" browser open 'file:///etc/passwd' >"$tmp/file-url.out" 2>"$tmp/file-url.err"; then
  fail "a file URL opened in the browser"
fi
if ! grep -Fq 'web address' "$tmp/file-url.err"; then
  fail "a file URL was not refused"
fi

if ! KG_THREAD_ID=$thread "$binary" --json browser open "http://127.0.0.1:${port}/" \
  >"$tmp/driven.json" 2>"$tmp/driven.err"; then
  echo "browser: $(cat "$tmp/driven.err")" >&2
  fail "kg browser open failed"
fi
if ! grep -Fq "kagan-browser-page-$token" "$tmp/driven.json"; then
  fail "kg browser open did not report the title the page's script set"
fi

i=0
while :; do
  if [ -f "$tmp/tokens" ] && grep -Fxq "$token" "$tmp/tokens"; then
    break
  fi
  alive || fail "the app exited before the page posted its token"
  [ "$i" -lt 20 ] || fail "the page never posted its token back"
  i=$((i + 1))
  sleep 1
done

i=0
while :; do
  if KG_THREAD_ID=$thread "$binary" --json browser snapshot >"$tmp/snap.json" 2>/dev/null &&
    grep -Fq "\"name\":\"Mark\"" "$tmp/snap.json" &&
    grep -Fq "\"name\":\"Upload\"" "$tmp/snap.json" &&
    grep -Fq "kagan browser page $token" "$tmp/snap.json"; then
    break
  fi
  alive || fail "the app exited while reading the page"
  [ "$i" -lt 20 ] || fail "the page snapshot never showed Mark, Upload and the page's own text"
  i=$((i + 1))
  sleep 1
done

refs=$("$py" - "$tmp/snap.json" <<'PY'
import json, sys
snap = json.load(open(sys.argv[1]))["browser-snapshot"]
want = {("textbox", "Name"): "name", ("button", "Mark"): "mark", ("file", "Upload"): "upload"}
found = {}
for control in snap["controls"]:
    key = (control["role"], control["name"])
    if key in want:
        found[want[key]] = control["ref"]
missing = [name for name in want.values() if name not in found]
if missing:
    raise SystemExit("missing " + ", ".join(missing))
print(found["name"], found["mark"], found["upload"])
PY
) || fail "could not read the snapshot refs"
set -- $refs
name=$1
mark=$2
upload=$3

if KG_THREAD_ID=$thread "$binary" browser click "$upload" >"$tmp/upload.out" 2>"$tmp/upload.err"; then
  fail "a file input was accepted"
fi
if ! grep -Fq 'cannot choose a file' "$tmp/upload.err"; then
  fail "a file input did not say why"
fi

KG_THREAD_ID=$thread "$binary" browser fill "$name" ada >/dev/null || fail "could not fill the name"
KG_THREAD_ID=$thread "$binary" browser click "$mark" >/dev/null || fail "could not click Mark; a script dialog may have stalled it"

i=0
while :; do
  if KG_THREAD_ID=$thread "$binary" --json browser snapshot >"$tmp/after.json" 2>/dev/null &&
    grep -Fq 'marked ada' "$tmp/after.json"; then
    break
  fi
  alive || fail "the app exited after the click"
  [ "$i" -lt 10 ] || fail "the click did not mark the page"
  i=$((i + 1))
  sleep 1
done

paint present

# A host that does not exist never commits, so the page has no URL. Reading it
# used to panic while drawing the address and abort the app.
if ! KG_THREAD_ID=$thread "$binary" browser goto 'https://kagan-missing.invalid/' \
  >"$tmp/missing.out" 2>"$tmp/missing.err"; then
  alive || fail "a missing website crashed kagan"
  fail "a missing website was not opened: $(cat "$tmp/missing.err" 2>/dev/null || true)"
fi
alive || fail "a missing website crashed kagan"
"$binary" ui snapshot --json >"$snapshot" || fail "the window did not answer after a missing website"
grep -Fq 'right-tab-browser' "$snapshot" || fail "a missing website closed the Browser"

# The tab closes on the pink page, so the capture after it cannot pass on an older frame.
KG_THREAD_ID=$thread "$binary" browser goto "http://127.0.0.1:${port}/" >/dev/null ||
  fail "could not return to the local page"
paint present

"$binary" ui click right-tab-close-browser >/dev/null || fail "could not close the Browser"
alive || fail "the app exited when the Browser closed"

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    ! grep -Fq 'right-tab-browser' "$snapshot"; then
    break
  fi
  alive || fail "the app exited when the Browser closed"
  [ "$i" -lt 15 ] || fail "closing the Browser left the tab up"
  i=$((i + 1))
  sleep 1
done

if KG_THREAD_ID=$thread "$binary" browser snapshot >"$tmp/closed.json" 2>"$tmp/closed.err"; then
  fail "the page still answered after the tab closed"
fi

paint gone

if grep -Fq 'right-overlay-panel' "$snapshot"; then
  "$binary" ui click right-sidebar-toggle >/dev/null || fail "could not close the right drawer"
  i=0
  while :; do
    if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
      ! grep -Fq 'right-overlay-panel' "$snapshot"; then
      break
    fi
    alive || fail "the app exited when the right drawer closed"
    [ "$i" -lt 15 ] || fail "closing the right drawer left the overlay up"
    i=$((i + 1))
    sleep 1
  done
fi

alive || fail "the app exited after the Browser closed"

# A reply that holds a prototype fence draws a frame; the page inside it must paint too. The view
# once cancelled its own first load, so the frame drew and the page stayed blank.
ran=$("$binary" --json thread run --project-id "$project" --program opencode --link acp \
  --title "Prototype reply" --environment project-default) || fail "the chat thread did not start"
chat=$(printf '%s' "$ran" | "$py" -c 'import json,sys; print(json.load(sys.stdin)["thread"]["id"])')

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq "thread-$chat" "$snapshot"; then
    break
  fi
  alive || fail "the app exited before the chat appeared"
  [ "$i" -lt 20 ] || fail "the chat never appeared"
  i=$((i + 1))
  sleep 1
done
"$binary" ui click "thread-$chat" >/dev/null || fail "could not show the chat"
"$binary" thread send "$chat" prototype >/dev/null || fail "could not send to the chat"

i=0
while :; do
  if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
    grep -Fq 'chat-prototype-' "$snapshot"; then
    break
  fi
  alive || fail "the app exited before the reply"
  [ "$i" -lt 20 ] || fail "the reply's prototype fence drew no frame"
  i=$((i + 1))
  sleep 1
done

# Where the page sits, so a capture that misses it says whether the frame was on screen.
"$py" - "$snapshot" <<'PY'
import json
import sys

for element in json.load(open(sys.argv[1]))["ui"]["elements"]:
    if element["id"].startswith('Name("chat-prototype-') and element["id"].endswith('-page")'):
        print("browser: the prototype page is", element.get("visible"), element.get("bounds"))
PY

paint present prototype

echo "browser: ok"
