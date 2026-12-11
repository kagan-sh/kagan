#!/bin/sh
# Colors and sizes come from the design layer (docs/look.md), never literals in views.
# Outside any `design` or `theme` path, a view may not hold a colour literal, a raw kit Button::new,
# a numeric px() or rems(), an opacity that is not a design::alpha name, a border 2 or thicker, a
# literal rounded(px(..)), a geometry const, or a non-zero _N() spacing shorthand. Every count is
# ratcheted per file and per rule by .config/design-baseline.txt, which may only go down: run
# `sh scripts/view-colors.sh --baseline` after a migration that lowers one.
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
INT = re.compile(
    r"\b0x[0-9a-fA-F](?:_?[0-9a-fA-F]){5}(?:(?:_?[0-9a-fA-F]){2})?"
    r"(?:_?(?:[ui](?:8|16|32|64|128|size)))?\b",
    re.IGNORECASE,
)

SETTERS = (
    "gap|p|px|py|pl|pr|pt|pb|w|h|size|min_w|min_h|max_w|max_h|"
    "top|bottom|left|right|inset|m|mx|my|mt|mb|ml|mr"
)
RULES = {
    # A bare pixel anywhere, such as .p(px(12.)) or px(8.) in a call.
    "px": re.compile(r"(?<![A-Za-z_])px\(\s*(?!0(?:\.0*)?\s*\))[0-9]+(?:\.[0-9]*)?\s*\)"),
    # GPUI's fixed-step helpers: they do not follow a theme's density. _0 resets are layout only.
    "shorthand": re.compile(r"\.(?:" + SETTERS + r")_(?:[1-9][0-9]*|0p5)\(\)"),
    "rems": re.compile(r"(?<![A-Za-z_])rems\(\s*[0-9]"),
    # A geometry size named in a view instead of a token or a design::geometry file.
    "const": re.compile(
        r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?const\s+[A-Z][A-Z0-9_]*\s*:\s*"
        r"(?:f32|f64|gpui_kit::Rems|Rems|Pixels)\s*="
    ),
    # A raw kit button instead of design::Button or design::IconButton.
    "button": re.compile(r"(?<![A-Za-z_])Button::new"),
    "border": re.compile(r"\.border(?:_[tblrxy])?_[2-9]\(\)"),
    "rounded": re.compile(r"\.rounded\(\s*px\(\s*[0-9]"),
}
OPACITY = re.compile(r"\.opacity\(")
CFG_TEST = re.compile(
    r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{"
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
        if "design" in path.parts or "theme" in path.parts:
            continue
        yield path


def strip_test_modules(text: str) -> str:
    out = []
    index = 0
    for match in CFG_TEST.finditer(text):
        if match.start() < index:
            continue
        out.append(text[index : match.start()])
        depth = 0
        at = match.end() - 1
        while at < len(text):
            char = text[at]
            if char == "{":
                depth += 1
            elif char == "}":
                depth -= 1
                if depth == 0:
                    break
            at += 1
        index = at + 1
    out.append(text[index:])
    return "".join(out)


def opacity_hits(text: str) -> int:
    """A translucent shade written as a number: zero is absence, a name is design::alpha."""
    hits = 0
    for match in OPACITY.finditer(text):
        depth = 1
        at = match.end()
        while at < len(text) and depth:
            if text[at] == "(":
                depth += 1
            elif text[at] == ")":
                depth -= 1
            at += 1
        argument = text[match.end() : at - 1].strip()
        number = re.match(r"[0-9]+(?:\.[0-9]*)?", argument)
        if number is None:
            continue
        if float(number.group(0)) != 0.0:
            hits += 1
    return hits


def line_hits(text: str):
    hits = []
    for i, line in enumerate(text.splitlines(), 1):
        if HEX.search(line) or CTOR.search(line) or INT.search(line):
            hits.append((i, line.strip()))
    return hits


def design_counts(text: str) -> dict[str, int]:
    counts = {rule: len(pattern.findall(text)) for rule, pattern in RULES.items()}
    counts["opacity"] = opacity_hits(text)
    return {rule: count for rule, count in counts.items() if count}


def read_baseline() -> dict[tuple[str, str], int]:
    counts: dict[tuple[str, str], int] = {}
    if not BASELINE.is_file():
        return counts
    for raw in BASELINE.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        path, _, value = line.rpartition(":")
        head, _, rule = path.strip().rpartition(" ")
        counts[(head, rule)] = int(value.strip())
    return counts


errors: list[str] = []
counts: dict[tuple[str, str], int] = {}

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
    for rule, count in design_counts(strip_test_modules(text)).items():
        counts[(rel, rule)] = count

if write_baseline:
    BASELINE.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "# Layout literals per view file and rule, a count that may only go down.",
        "# Format: <file> <rule>: <count>. Rules: px, shorthand, rems, const, button,",
        "# opacity, border, rounded. Regenerate after a migration lowers a file:",
        "#   sh scripts/view-colors.sh --baseline",
        "",
    ]
    for rel, rule in sorted(counts):
        lines.append(f"{rel} {rule}: {counts[(rel, rule)]}")
    BASELINE.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(
        f"view-colors: wrote {BASELINE} with {len(counts)} file-rule lines in "
        f"{len({rel for rel, _ in counts})} view files"
    )
    sys.exit(0)

# A scratch tree has no baseline: every hit there is new, so the CI probe fails as it must.
baseline = read_baseline() if str(root) == "." else {}
for (rel, rule), count in sorted(counts.items()):
    allowed = baseline.get((rel, rule), 0)
    if count > allowed:
        errors.append(
            f"view-colors: {rel} {rule}: {count}, baseline {allowed}. "
            "Use crate::design: a button kind, a token, a fixed size, a design::alpha name or a "
            "size named in design/geometry."
        )
    elif count < allowed:
        print(f"lower the baseline for {rel} {rule}: {allowed} -> {count}")

for rel, rule in sorted(baseline):
    if (rel, rule) not in counts:
        print(f"lower the baseline for {rel} {rule}: {baseline[(rel, rule)]} -> 0")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)

print("view-colors: views use theme tokens")
PY
