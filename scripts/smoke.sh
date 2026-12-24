#!/bin/sh
# Linux has no `kg ui screenshot`; `--strict` turns that into a failure.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

usage() {
  echo "usage: sh scripts/smoke.sh [--scene <name>]... [--binary <path>] [--keep] [--strict] [--no-keyboard]"
}

binary=target/debug/kg
keep=0
strict=0
keyboard=1
scenes=
while [ $# -gt 0 ]; do
  case $1 in
    --scene)
      [ $# -ge 2 ] || { usage >&2; exit 2; }
      scenes="$scenes $2"
      shift 2
      ;;
    --binary)
      [ $# -ge 2 ] || { usage >&2; exit 2; }
      binary=$2
      shift 2
      ;;
    --keep)
      keep=1
      shift
      ;;
    --strict)
      strict=1
      shift
      ;;
    --no-keyboard)
      keyboard=0
      shift
      ;;
    --help)
      usage
      exit 0
      ;;
    *)
      echo "smoke: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

for scene in $scenes; do
  case $scene in
    *[!A-Za-z0-9_-]* | '')
      echo "smoke: unknown scene: $scene" >&2
      exit 2
      ;;
  esac
  [ -f "scripts/smoke-scenes/$scene.sh" ] || {
    echo "smoke: unknown scene: $scene" >&2
    exit 2
  }
done

if [ ! -x "$binary" ]; then
  if [ "$binary" != target/debug/kg ]; then
    echo "smoke: $binary is missing or not executable" >&2
    exit 1
  fi
  echo "smoke: building $binary" >&2
  if ! cargo build -p kg --locked; then
    echo "smoke: cargo build -p kg --locked failed" >&2
    exit 1
  fi
  [ -x "$binary" ] || { echo "smoke: $binary is missing after the build" >&2; exit 1; }
fi
binary=$(CDPATH= cd -- "$(dirname "$binary")" && pwd)/$(basename "$binary")

# Own data dir and socket, so the caller's app is left alone; the path must fit sun_path
# (103 bytes on macOS), and a mktemp folder does.
tmp=$(mktemp -d) || { echo "smoke: cannot make a temp folder" >&2; exit 1; }
chmod 700 "$tmp"

# A scene thread's own environment cannot name a thread outside this isolated app.
unset KG_THREAD_ID KG_PROJECT_ID KG_ENVIRONMENT_ID KG_CLI

py=$(command -v python3 || command -v python || true)
KG_NO_START=1
SMOKE_SKIPPED_FILE=$tmp/skipped
export KG_NO_START SMOKE_SKIPPED_FILE

log=
app=

# A zombie is not a running app; `kill -0` cannot tell them apart.
alive() {
  state=$(ps -p "$app" -o stat= 2>/dev/null | tr -d '[:space:]')
  [ -n "$state" ] || return 1
  case $state in
  Z*) return 1 ;;
  esac
  return 0
}

cleanup() {
  [ -n "$app" ] || return 0
  if alive; then
    for child in $(ps -ax -o pid= -o ppid= | awk -v parent="$app" '$2 == parent { print $1 }'); do
      kill "$child" 2>/dev/null || true
    done
    kill "$app" 2>/dev/null || true
  fi
}
trap cleanup EXIT

fail() {
  echo "smoke: $1" >&2
  echo "smoke: kept $tmp" >&2
  if [ -n "$log" ]; then
    echo "smoke: log $log" >&2
    if [ -f "$log" ]; then
      tail -40 "$log" >&2
    fi
  fi
  exit 1
}

# Each app gets its own chmod-700 temp folder, data folder and socket.
new_app_dir() {
  dir=$(mktemp -d "$tmp/sc-XXXXXX") || fail "cannot make a temp folder"
  chmod 700 "$dir"
  printf '%s\n' "$dir"
}

start_app() {
  app_dir=$1
  KG_DATA_DIR=$app_dir/data
  KG_SOCKET=$app_dir/kg.sock
  export KG_DATA_DIR KG_SOCKET
  log=$app_dir/app.log
  snapshot=$app_dir/snapshot.json

  "$binary" --offscreen >>"$log" 2>&1 &
  app=$!

  # Clients never start an app here (KG_NO_START=1), so readiness is the socket file, not `kg status`.
  i=0
  while [ ! -S "$KG_SOCKET" ]; do
    alive || fail "$binary exited before it made its socket"
    [ "$i" -lt 30 ] || fail "$binary made no socket within 30s"
    i=$((i + 1))
    sleep 1
  done
  alive || fail "the app exited before answering kg status"

  "$binary" status >/dev/null || fail "kg status failed"
  "$binary" open >/dev/null || fail "kg open failed"
  alive || fail "the app exited after kg open"

  i=0
  while :; do
    if "$binary" ui snapshot --json >"$snapshot" 2>/dev/null &&
      grep -Fq '"id":"Name(\"sidebar-new-thread\")"' "$snapshot"; then
      break
    fi
    [ "$i" -lt 15 ] || fail "the window never showed the sidebar's New thread control; see $snapshot"
    i=$((i + 1))
    sleep 1
  done
}

stop_app() {
  "$binary" window quit >/dev/null || fail "kg window quit failed"

  i=0
  while alive; do
    i=$((i + 1))
    if [ "$i" -ge 15 ]; then
      fail "the app did not quit within 15s"
    fi
    sleep 1
  done
  app=
  rm -f "$KG_SOCKET"
}

welcome_dir=$(new_app_dir)
start_app "$welcome_dir"
cp "$welcome_dir/snapshot.json" "$tmp/snapshot.json"

shot=$tmp/smoke.png
if "$binary" ui screenshot "$shot" --json >"$tmp/capture.json" 2>&1; then
  [ -s "$shot" ] || fail "ui screenshot wrote no image to $shot"
  if grep -q '"current":false' "$tmp/capture.json"; then
    if [ "$strict" -eq 1 ]; then
      fail "the window had not drawn a new frame before the screenshot"
    fi
    echo "smoke: warning: the window had not drawn a new frame; the image may show an earlier state" >&2
  fi
else
  if [ "$strict" -eq 1 ]; then
    fail "ui screenshot failed: $(tr -d '\n' <"$tmp/capture.json")"
  fi
  echo "smoke: warning: ui screenshot failed: $(tr -d '\n' <"$tmp/capture.json")" >&2
fi

alive || fail "the app exited before the end of the run"
stop_app

base_path=$PATH
base_home=${HOME:-}
base_shell=${SHELL:-}
base_xdg_data_home=${XDG_DATA_HOME-}
base_xdg_data_home_set=${XDG_DATA_HOME+x}
base_codex_home=${CODEX_HOME-}
base_codex_home_set=${CODEX_HOME+x}
base_kg_usage_opencode_url=${KG_USAGE_OPENCODE_URL-}
base_kg_usage_opencode_url_set=${KG_USAGE_OPENCODE_URL+x}
for scene in $scenes; do
  scene_dir=$(new_app_dir)
  PATH=$base_path
  if [ -n "$base_home" ]; then
    HOME=$base_home
    export HOME
  fi
  if [ -n "$base_shell" ]; then
    SHELL=$base_shell
    export SHELL
  fi
  if [ -n "$base_xdg_data_home_set" ]; then
    XDG_DATA_HOME=$base_xdg_data_home
    export XDG_DATA_HOME
  else
    unset XDG_DATA_HOME
  fi
  if [ -n "$base_codex_home_set" ]; then
    CODEX_HOME=$base_codex_home
    export CODEX_HOME
  else
    unset CODEX_HOME
  fi
  if [ -n "$base_kg_usage_opencode_url_set" ]; then
    KG_USAGE_OPENCODE_URL=$base_kg_usage_opencode_url
    export KG_USAGE_OPENCODE_URL
  else
    unset KG_USAGE_OPENCODE_URL
  fi
  case " $scene " in
  *" chat "*)
    mkdir -p "$scene_dir/bin"
    printf '#!/bin/sh\nexec "%s" "%s/scripts/acp-standin.py" "$@"\n' "$py" "$PWD" >"$scene_dir/bin/opencode"
    chmod +x "$scene_dir/bin/opencode"
    PATH=$scene_dir/bin:$base_path
    ;;
  *" usage "*|*" usage-sign-in "*)
    mkdir -p "$scene_dir/bin" "$scene_dir/xdg" "$scene_dir/home"
    XDG_DATA_HOME=$scene_dir/xdg
    CODEX_HOME=$scene_dir/no-codex
    HOME=$scene_dir/home
    SHELL=/nonexistent
    KG_USAGE_OPENCODE_URL=http://127.0.0.1:47833
    export XDG_DATA_HOME CODEX_HOME HOME SHELL KG_USAGE_OPENCODE_URL
    PATH=$scene_dir/bin:/usr/bin:/bin:/usr/sbin:/sbin
    ;;
  esac
  export PATH
  if [ "$scene" = settings-plugin ]; then
    # The plugin host reads its installed rows at start, so seed this scene's own database and
    # then open its app on that data folder.
    start_app "$scene_dir"
    stop_app
    SMOKE_SCENE_PHASE=seed sh "scripts/smoke-scenes/$scene.sh" "$binary" "$scene_dir" ||
      fail "scene $scene could not seed its plugins"
  fi
  start_app "$scene_dir"
  sh "scripts/smoke-scenes/$scene.sh" "$binary" "$scene_dir" || fail "scene $scene failed"
  alive || fail "the app exited during scene $scene"

  "$binary" ui snapshot --json >"$tmp/snapshot-$scene.json" || fail "no $scene snapshot"
  for look in dark light; do
    "$binary" theme set night "$look" >/dev/null || fail "could not set the $look mode for scene $scene"
    capture=$tmp/capture-$scene-$look.json
    "$binary" ui screenshot "$tmp/$scene-$look.png" --json >"$capture" 2>&1 ||
      fail "no $scene $look shot: $(tr -d '\n' <"$capture")"
    [ -s "$tmp/$scene-$look.png" ] || fail "ui screenshot wrote no image for $scene $look"
    if grep -q '"current":false' "$capture"; then
      if [ "$strict" -eq 1 ]; then
        fail "the $scene $look window had not drawn a new frame before the screenshot"
      fi
      echo "smoke: warning: the $scene $look window had not drawn a new frame; the image may show an earlier state" >&2
    fi
    case $look in
    dark) sky=0b111c ;;
    light) sky=ebe7db ;;
    esac
    got=$("$py" scripts/smoke-scenes/look-pixel.py "$tmp/$scene-$look.png" 5 5)
    [ "$got" = "$sky" ] || fail "the $scene $look capture has sky #$got, not #$sky"
  done
  if cmp -s "$tmp/$scene-dark.png" "$tmp/$scene-light.png"; then
    fail "the $scene dark and light captures are identical"
  fi
  echo "smoke: scene $scene snapshot $tmp/snapshot-$scene.json"
  echo "smoke: scene $scene screenshots $tmp/$scene-dark.png $tmp/$scene-light.png"
  stop_app
done

if [ "$keyboard" -eq 1 ]; then
  command -v python3 >/dev/null 2>&1 || {
    echo "smoke: python3 is needed for the keyboard-only harness; pass --no-keyboard to skip it" >&2
    exit 1
  }
  if ! python3 scripts/keyboard.py --binary "$binary"; then
    echo "smoke: the keyboard-only harness failed" >&2
    exit 1
  fi
fi

skipped=0
if [ -s "$SMOKE_SKIPPED_FILE" ]; then
  skipped=$(wc -l <"$SMOKE_SKIPPED_FILE" | tr -d ' ')
fi
if [ "$skipped" -gt 0 ]; then
  echo "smoke: ok ($skipped webview pixel proofs skipped: page pixels not proven offscreen)"
else
  echo "smoke: ok"
fi
echo "smoke: snapshot $tmp/snapshot.json"
if [ -s "$shot" ]; then
  echo "smoke: screenshot $shot"
else
  echo "smoke: screenshot missing (see the warning above)"
fi
if [ "$keep" -eq 1 ]; then
  echo "smoke: kept $tmp"
else
  rm -rf "$tmp"
fi
