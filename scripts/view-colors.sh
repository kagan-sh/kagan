#!/bin/sh
# Colors and layout sizes come from the design layer (docs/look.md), never literals in views.
# Outside crates/ui/src/theme/ and crates/ui/src/design/, a view may not hold a colour literal, a
# numeric px() in a layout setter, a non-zero _N() spacing shorthand, a literal rounded(px(..)) or
# a numeric layout const. Those counts are ratcheted by .config/design-baseline.txt, which may
# only go down: run `sh scripts/view-colors.sh --baseline` after a migration that lowers one.
set -eu

cd "$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)"
root=.
write_baseline=0
if [ "${1:-}" = --baseline ]; then
  write_baseline=1
elif [ -n "${1:-}" ]; then
  root=$1
fi

exec python3 - "$root" "$write_baseline" <<'PY'
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
write_baseline = sys.argv[2] == "1"

HEX = re.compile(r"#([0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3})\b")
CTOR = re.compile(r"(?<!\.)\b(?:rgb|rgba|hsl|hsla)\s*\(")
# Six or eight hex digits, underscores between digits, optional Rust integer suffix.
INT = re.compile(
    r"\b0x[0-9a-fA-F](?:_?[0-9a-fA-F]){5}(?:(?:_?[0-9a-fA-F]){2})?"
    r"(?:_?(?:[ui](?:8|16|32|64|128|size)))?\b",
    re.IGNORECASE,
)

SETTERS = (
    "gap|p|px|py|pl|pr|pt|pb|w|h|size|min_w|min_h|max_w|max_h|"
    "top|bottom|left|right|inset|m|mx|my|mt|mb|ml|mr"
)
# A bare pixel in a layout setter, such as .p(px(12.)). A named value is the way out.
PIXELS = re.compile(
    r"\.(?:" + SETTERS + r")\(\s*px\(\s*[0-9]+(?:\.[0-9]*)?\s*\)\s*\)"
)
# GPUI's fixed-step helpers, such as .gap_2(): they do not follow a theme's density. _0 resets
# lay out without styling and are allowed.
SHORTHAND = re.compile(r"\.(?:" + SETTERS + r")_[1-9][0-9]*\(\)")
ROUNDED = re.compile(r"\.rounded\(\s*px\(\s*[0-9]")
CONST = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?const\s+[A-Z][A-Z0-9_]*\s*:\s*"
    r"(?:f32|f64|usize|u8|u16|u32|u64|i8|i16|i32|i64|isize)\s*=\s*[0-9]",
    re.MULTILINE,
)
BASELINE = Path(".config/design-baseline.txt")

def product_rs(directory: Path):
    if not directory.is_dir():
        return
    for path in sorted(directory.rglob("*.rs")):
        name = path.name
        if name == "tests.rs" or name.endswith("_test.rs"):
            continue
        if "tests" in path.parts:
            continue
        if name == "theme.rs" or path.parent.name in ("theme", "design"):
            continue
        yield path

def line_hits(text: str):
    hits = []
    for i, line in enumerate(text.splitlines(), 1):
        if HEX.search(line) or CTOR.search(line) or INT.search(line):
            hits.append((i, line.strip()))
    return hits

def design_counts(text: str) -> dict[str, int]:
    return {
        "px()": len(PIXELS.findall(text)),
        "shorthand": len(SHORTHAND.findall(text)),
        "rounded": len(ROUNDED.findall(text)),
        "const": len(CONST.findall(text)),
    }

def read_baseline() -> dict[str, int]:
    counts: dict[str, int] = {}
    if not BASELINE.is_file():
        return counts
    for raw in BASELINE.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        path, _, value = line.rpartition(":")
        counts[path.strip()] = int(value.strip())
    return counts

errors: list[str] = []
counts: dict[str, dict[str, int]] = {}

ui = root / "crates" / "ui" / "src"
for path in product_rs(ui):
    rel = str(path.relative_to(root))
    text = path.read_text(encoding="utf-8")
    for lineno, line in line_hits(text):
        errors.append(
            f"view-colors: {rel}:{lineno}: color literal in a view. "
            "Colors come from the Workbench theme tokens (docs/look.md), "
            "never literals in views.\n"
            f"    {line}"
        )
    found = design_counts(text)
    if sum(found.values()):
        counts[rel] = found

if write_baseline:
    BASELINE.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "# Layout literals per view file, a count that may only go down.",
        "# Format: <file>: <count>. Regenerate after a migration lowers a file:",
        "#   sh scripts/view-colors.sh --baseline",
        "",
    ]
    for rel in sorted(counts):
        lines.append(f"{rel}: {sum(counts[rel].values())}")
    BASELINE.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"view-colors: wrote {BASELINE} with {len(counts)} view files")
    sys.exit(0)

# A scratch tree has no baseline: every hit there is new, so the CI probe fails as it must.
baseline = read_baseline() if str(root) == "." else {}
for rel, found in counts.items():
    total = sum(found.values())
    allowed = baseline.get(rel, 0)
    if total > allowed:
        detail = ", ".join(f"{rule} {n}" for rule, n in found.items() if n)
        errors.append(
            f"view-colors: {rel}: {total} layout literal(s), baseline {allowed} ({detail}). "
            "Use crate::design tokens or a fixed size named in crate::design::fixed."
        )
    elif total < allowed:
        print(f"lower the baseline for {rel}: {allowed} -> {total}")

for rel in baseline:
    if rel not in counts:
        print(f"lower the baseline for {rel}: {baseline[rel]} -> 0")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)

print("view-colors: views use theme tokens")
PY
