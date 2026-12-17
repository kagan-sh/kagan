#!/bin/sh
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

# macOS and Linux ship shasum; a machine without it hashes with sha256sum.
sha256() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    sha256sum "$1" | awk '{ print $1 }'
  fi
}

lock=$(sha256 Cargo.lock)
crates=$(mktemp)
trap 'rm -f "$crates"' EXIT

cargo about generate --offline --locked --fail -c .config/about.toml \
  --manifest-path crates/kg/Cargo.toml \
  .config/about.hbs --output-file "$crates"

out=assets/THIRD-PARTY-NOTICES.txt
{
  echo "Third-party notices for the kg binary."
  echo "cargo-lock $lock"
  echo
  echo "kagan itself is Apache-2.0. See LICENSE."
  echo
  echo "The window, the terminal, the wordmark and the welcome title use these fonts. Each is under the SIL Open Font License 1.1."
  echo
  echo "--------------------------------------------------------------------------------"
  echo "Inter"
  echo "--------------------------------------------------------------------------------"
  cat assets/fonts/Inter-OFL.txt
  echo
  echo "--------------------------------------------------------------------------------"
  echo "JetBrains Mono"
  echo "--------------------------------------------------------------------------------"
  cat assets/fonts/JetBrainsMono-OFL.txt
  echo
  echo "--------------------------------------------------------------------------------"
  echo "Instrument Serif"
  echo "--------------------------------------------------------------------------------"
  cat assets/fonts/InstrumentSerif-OFL.txt
  echo
  echo "--------------------------------------------------------------------------------"
  echo "Agent marks in the program picker"
  echo "--------------------------------------------------------------------------------"
  cat assets/agents/README.md
  echo
  echo "--- Primer Octicons (copilot.svg) ---"
  cat assets/agents/Primer-MIT.txt
  echo
  echo "--------------------------------------------------------------------------------"
  echo "kg-script: ported gpui-shell tests"
  echo "--------------------------------------------------------------------------------"
  cat crates/script/NOTICE
  echo
  echo "--------------------------------------------------------------------------------"
  echo "kg-kit: vendored GPUI Kit subset"
  echo "--------------------------------------------------------------------------------"
  cat vendor/kit/NOTICE
  echo
  cat vendor/kit/LICENSE-APACHE
  echo
  cat vendor/kit/src/icons/LICENSE-LUCIDE
  echo
  echo "Crate licenses follow. Each block is the license text and the crates that use it."
  echo
  cat "$crates"
} > "$out"

python3 - "$out" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
needles = [
    "SIL Open Font License",
    "Inter",
    "JetBrains Mono",
    "Instrument Serif",
    "Apache License",
    "Permission is hereby granted",
    "THE SOFTWARE IS PROVIDED",
]
missing = [needle for needle in needles if needle not in text]
if missing or "&quot;" in text or len(text) < 100_000:
    raise SystemExit(f"notices: incomplete ({missing or 'escaped or short'})")
print(f"notices: {path} {path.stat().st_size} bytes")
PY
