#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-"$ROOT/target"}"
if [[ "$TARGET_DIR" != /* ]]; then
  TARGET_DIR="$ROOT/$TARGET_DIR"
fi

TARGET="${KAGAN_IOS_TARGET:-aarch64-apple-ios-sim}"
IS_DEVICE=0
if [[ "$TARGET" != *-sim ]]; then
  IS_DEVICE=1
fi
PROFILE="${KAGAN_IOS_PROFILE:-$([[ "$IS_DEVICE" == 1 ]] && printf release || printf dev)}"
APP_DIR="$TARGET_DIR/phone-ios/KaganPhone.app"
IPA_STAGING_DIR="$TARGET_DIR/phone-ios/ipa"
IPA_PATH="$TARGET_DIR/phone-ios/KaganPhone.ipa"
SIGN_IDENTITY="${KAGAN_IOS_SIGN_IDENTITY:-}"
PROVISIONING_PROFILE="${KAGAN_IOS_PROVISIONING_PROFILE:-}"
MARKETING_VERSION="${KAGAN_IOS_VERSION:-}"
BUILD_NUMBER="${KAGAN_IOS_BUILD_NUMBER:-}"

if [[ -z "$MARKETING_VERSION" ]]; then
  MARKETING_VERSION="$(awk '
    /^\[workspace\.package\]$/ { section = 1; next }
    /^\[/ { section = 0 }
    section && $1 == "version" { gsub(/"/, "", $3); print $3; exit }
  ' "$ROOT/Cargo.toml")"
  MARKETING_VERSION="${MARKETING_VERSION:-0.1.0}"
fi
if [[ -z "$BUILD_NUMBER" ]]; then
  BUILD_NUMBER="$(python3 - "$ROOT/phone/ios/Info.plist" <<'PY'
import plistlib, sys

with open(sys.argv[1], "rb") as fh:
    print(plistlib.load(fh).get("CFBundleVersion", "1"))
PY
)"
fi
if [[ ! "$BUILD_NUMBER" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]]; then
  printf 'KAGAN_IOS_BUILD_NUMBER must be up to three dot-separated integers, got: %s\n' "$BUILD_NUMBER" >&2
  exit 1
fi
if [[ -n "$PROVISIONING_PROFILE" && ! -f "$PROVISIONING_PROFILE" ]]; then
  printf 'KAGAN_IOS_PROVISIONING_PROFILE does not exist: %s\n' "$PROVISIONING_PROFILE" >&2
  exit 1
fi
if [[ -n "$PROVISIONING_PROFILE" && -z "$SIGN_IDENTITY" ]]; then
  printf 'KAGAN_IOS_PROVISIONING_PROFILE requires KAGAN_IOS_SIGN_IDENTITY\n' >&2
  exit 1
fi

cd "$ROOT"
mkdir -p "$TARGET_DIR"

BUILD_OUT="$(mktemp "$TARGET_DIR/kagan-phone-ios-build.XXXXXX")"
TMP_DIR="$(mktemp -d "$TARGET_DIR/kagan-phone-ios-package.XXXXXX")"
ENTITLEMENTS_OUT="$TMP_DIR/KaganPhone.entitlements"
trap 'rm -f "$BUILD_OUT"; rm -rf "$TMP_DIR"' EXIT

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
chmod +x "$APP_DIR/kagan-phone"
cp "$ROOT/phone/ios/Info.plist" "$APP_DIR/Info.plist"
rm -f "$APP_DIR/embedded.mobileprovision" "$ENTITLEMENTS_OUT"
mkdir -p "$(dirname "$ENTITLEMENTS_OUT")"

ACT_PLATFORM="iphonesimulator"
if [[ "$IS_DEVICE" == 1 ]]; then
  ACT_PLATFORM="iphoneos"
fi
PARTIAL_PLIST="$TMP_DIR/actool-partial-info.plist"
xcrun actool "$ROOT/phone/ios/Assets.xcassets" \
  --compile "$APP_DIR" \
  --platform "$ACT_PLATFORM" \
  --minimum-deployment-target 15.0 \
  --app-icon AppIcon \
  --output-partial-info-plist "$PARTIAL_PLIST"

RM_PROFILE_PATH="$PROVISIONING_PROFILE" \
  RM_ENTITLEMENTS_PATH="$ENTITLEMENTS_OUT" \
  python3 - "$APP_DIR/Info.plist" "$IS_DEVICE" "$MARKETING_VERSION" "$BUILD_NUMBER" "$PARTIAL_PLIST" <<'PY'
import os
import plistlib
import subprocess
import sys

plist_path, is_device, version, build, partial_plist_path = sys.argv[1:]
is_device = is_device == "1"
with open(plist_path, "rb") as fh:
    info = plistlib.load(fh)
with open(partial_plist_path, "rb") as fh:
    partial = plistlib.load(fh)
for key in ("CFBundleIcons", "CFBundleIconName"):
    if key in partial:
        info[key] = partial[key]

info["CFBundleIdentifier"] = "sh.kagan.phone"
info["CFBundleExecutable"] = "kagan-phone"
info["CFBundleShortVersionString"] = version
info["CFBundleVersion"] = build
info["MinimumOSVersion"] = "15.0"
info["UIDeviceFamily"] = [1]
if is_device:
    info["CFBundleSupportedPlatforms"] = ["iPhoneOS"]
    info["DTPlatformName"] = "iphoneos"
    info["LSRequiresIPhoneOS"] = True
    info["UIRequiredDeviceCapabilities"] = ["arm64"]
    sdk = "iphoneos"
else:
    info["CFBundleSupportedPlatforms"] = ["iPhoneSimulator"]
    info["DTPlatformName"] = "iphonesimulator"
    info["LSRequiresIPhoneOS"] = True
    info.pop("UIRequiredDeviceCapabilities", None)
    sdk = "iphonesimulator"

try:
    sdk_version = subprocess.check_output(
        ["xcrun", "--sdk", sdk, "--show-sdk-version"],
        stderr=subprocess.DEVNULL,
        text=True,
    ).strip()
except (OSError, subprocess.CalledProcessError):
    sdk_version = ""
if sdk_version:
    info["DTPlatformVersion"] = sdk_version
    info["DTSDKName"] = f"{sdk}{sdk_version}"

with open(plist_path, "wb") as fh:
    plistlib.dump(info, fh, sort_keys=False)

profile_path = os.environ.get("RM_PROFILE_PATH", "")
if profile_path:
    out_path = os.path.join(os.path.dirname(plist_path), "embedded.mobileprovision")
    with open(profile_path, "rb") as src, open(out_path, "wb") as dst:
        dst.write(src.read())
    xml = subprocess.check_output(
        ["security", "cms", "-D", "-i", profile_path],
        stderr=subprocess.DEVNULL,
    )
    profile = plistlib.loads(xml)
    entitlements_path = os.environ["RM_ENTITLEMENTS_PATH"]
    with open(entitlements_path, "wb") as fh:
        plistlib.dump(profile.get("Entitlements", {}), fh)
PY

if [[ -n "$SIGN_IDENTITY" ]]; then
  CODESIGN_ARGS=(--force --sign "$SIGN_IDENTITY" --timestamp)
  if [[ -f "$ENTITLEMENTS_OUT" ]]; then
    CODESIGN_ARGS+=(--entitlements "$ENTITLEMENTS_OUT")
  fi
  codesign "${CODESIGN_ARGS[@]}" "$APP_DIR"
else
  codesign --force --sign - "$APP_DIR"
fi
codesign --verify --deep --strict "$APP_DIR"
printf 'Built GPUI iOS app bundle: %s\n' "$APP_DIR"

if [[ "$IS_DEVICE" == 1 || "${KAGAN_IOS_PACKAGE_IPA:-0}" == "1" ]]; then
  rm -rf "$IPA_STAGING_DIR" "$IPA_PATH"
  mkdir -p "$IPA_STAGING_DIR/Payload"
  cp -R "$APP_DIR" "$IPA_STAGING_DIR/Payload/KaganPhone.app"
  (cd "$IPA_STAGING_DIR" && zip -qry "$IPA_PATH" Payload)
  rm -rf "$IPA_STAGING_DIR"
  printf 'Packaged iOS app archive: %s\n' "$IPA_PATH"
fi
