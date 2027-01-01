#!/bin/sh
# Settings open on the Remote page with an active pairing QR code and headless Linux guidance.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

if [ "${SMOKE_SCENE_PHASE:-}" = "seed" ]; then
  exit 0
fi

"$binary" settings open >/dev/null
wait_snapshot "the Remote settings section" "settings-section-remote"
"$binary" ui click "settings-section-remote" >/dev/null
wait_snapshot "the This computer group" "settings-group-this-host"
wait_snapshot "the Remote hosts group" "settings-group-remote-hosts"
wait_snapshot "the headless Linux guide" "setting-row-remote-hosts-linux-guide"
"$binary" ui click "remote-host-enabled" >/dev/null
wait_value "remote-host-enabled" "on" "Allow remote connections enabled"
wait_snapshot "the Generate link button" "remote-host-generate"
"$binary" ui click "remote-host-generate" >/dev/null
wait_snapshot "the pairing QR code" "remote-host-qr"
wait_snapshot "the verification code" "remote-host-code"
wait_snapshot "the Copy link button" "remote-host-copy"
