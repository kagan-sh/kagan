#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IOS_DIR="$ROOT/phone/ios"

command -v xcodegen >/dev/null || { echo "xcodegen is required: brew install xcodegen" >&2; exit 1; }
command -v xcodebuild >/dev/null || { echo "xcodebuild is required (Xcode CLI tools)" >&2; exit 1; }

(cd "$IOS_DIR" && xcodegen generate)

DEST="${KAGAN_IOS_DEST:-generic/platform=iOS Simulator}"
xcodebuild \
  -project "$IOS_DIR/KaganPhone.xcodeproj" \
  -scheme KaganPhone \
  -destination "$DEST" \
  -configuration Debug \
  CODE_SIGNING_ALLOWED=NO \
  build
