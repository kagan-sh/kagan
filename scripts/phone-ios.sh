#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-"$ROOT/target"}"
if [[ "$TARGET_DIR" != /* ]]; then
  TARGET_DIR="$ROOT/$TARGET_DIR"
fi

TARGET="${KAGAN_IOS_TARGET:-aarch64-apple-ios-sim}"
PROFILE="${KAGAN_IOS_PROFILE:-dev}"
APP_DIR="$TARGET_DIR/phone-ios/KaganPhone.app"

BUILD_OUT="$(mktemp "$TARGET_DIR/kagan-phone-ios-build.XXXXXX")"
trap 'rm -f "$BUILD_OUT"' EXIT

cd "$ROOT"
mkdir -p "$TARGET_DIR"

EXTRA_ARGS=()
if [[ "$PROFILE" == "release" ]]; then
  EXTRA_ARGS+=(--release)
fi

IPHONEOS_DEPLOYMENT_TARGET=15.0 \
  cargo build -p kg-phone --bin kagan-phone --target "$TARGET" \
  ${EXTRA_ARGS[@]+"${EXTRA_ARGS[@]}"} \
  --message-format=json-render-diagnostics "$@" > "$BUILD_OUT"

EXECUTABLE="$(python3 - "$BUILD_OUT" <<'PY'
import json, sys

with open(sys.argv[1]) as fh:
    bins = [
        ev["executable"]
        for ev in map(json.loads, fh)
        if ev.get("reason") == "compiler-artifact"
        and ev.get("target", {}).get("name") == "kagan-phone"
        and "bin" in ev.get("target", {}).get("kind", [])
        and ev.get("executable")
    ]
if len(bins) != 1:
    sys.exit(f"Expected 1 kagan-phone binary, found {len(bins)}")
print(bins[0])
PY
)"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR"
cp "$EXECUTABLE" "$APP_DIR/kagan-phone"
cp "$ROOT/phone/ios/Info.plist" "$APP_DIR/Info.plist"
codesign --force --sign - "$APP_DIR"
printf 'Built GPUI iOS app bundle: %s\n' "$APP_DIR"
