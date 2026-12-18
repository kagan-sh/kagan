#!/bin/sh
# Copy guard: runs jscpd with tests included (the config threshold is high so jscpd never fails on
# its own) and fails when clones or duplicated lines exceed .config/jscpd-baseline.txt.
# The baseline may only go down; raise it in the same PR for a deliberate kept copy with a Cost: line.
set -eu

self=$(CDPATH= cd -- "$(dirname "$0")" && pwd)/$(basename "$0")

if [ "${1:-}" = --selftest ]; then
  [ $# -eq 1 ] || { echo "jscpd-check: usage: jscpd-check.sh --selftest" >&2; exit 2; }
  probe=$(mktemp -d)
  trap 'rm -rf -- "${probe:?}"' EXIT
  mkdir -p "$probe/scripts" "$probe/.config"
  cp "$self" "$probe/scripts/jscpd-check.sh"
  printf '%s\n' 'clones 1' 'duplicated_lines 10' > "$probe/.config/jscpd-baseline.txt"
  cat > "$probe/jscpd" <<'EOF'
#!/bin/sh
out=
while [ $# -gt 0 ]; do
  if [ "$1" = --output ]; then out=$2; shift 2; continue; fi
  shift
done
printf '{"statistics":{"total":{"clones":%s,"duplicatedLines":%s}},"duplicates":[{"firstFile":{"name":"a.rs","start":1,"end":10},"secondFile":{"name":"b.rs","start":1,"end":10},"lines":10}]}\n' "$PROBE_CLONES" "$PROBE_LINES" > "$out/jscpd-report.json"
EOF
  chmod +x "$probe/jscpd"
  PROBE_CLONES=1 PROBE_LINES=10 sh "$probe/scripts/jscpd-check.sh" "$probe/jscpd"
  if PROBE_CLONES=2 PROBE_LINES=20 sh "$probe/scripts/jscpd-check.sh" "$probe/jscpd" > "$probe/out" 2>&1; then
    echo "jscpd-check: a raised count passed in the selftest" >&2
    exit 1
  fi
  grep -q 'clones 2, above the baseline of 1' "$probe/out" ||
    { echo "jscpd-check: the raised count was not reported" >&2; cat "$probe/out" >&2; exit 1; }
  grep -q 'a.rs:1-10 <-> b.rs:1-10' "$probe/out" ||
    { echo "jscpd-check: the copy was not printed" >&2; cat "$probe/out" >&2; exit 1; }
  echo "jscpd-check: selftest ok"
  exit 0
fi

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

write=0
if [ "${1:-}" = --baseline ]; then
  write=1
  shift
fi
if [ $# -eq 0 ]; then
  set -- jscpd
fi

baseline=.config/jscpd-baseline.txt
if [ ! -f "$baseline" ] && [ "$write" -eq 0 ]; then
  echo "jscpd-check: missing $baseline" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf -- "${tmp:?}"' EXIT

if ! "$@" --config .config/jscpd.json --reporters json --output "$tmp" > "$tmp/out" 2>&1; then
  cat "$tmp/out" >&2
  echo "jscpd-check: jscpd failed" >&2
  exit 1
fi

exec python3 -c '
import json
import os
import sys

report_path, baseline_path, write = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
with open(report_path, encoding="utf-8") as handle:
    report = json.load(handle)
total = report["statistics"]["total"]
clones = int(total["clones"])
lines = int(total["duplicatedLines"])

if write:
    keep = []
    if os.path.isfile(baseline_path):
        with open(baseline_path, encoding="utf-8") as handle:
            keep = [line.rstrip("\n") for line in handle if line.startswith("# Cost:")]
    header = [
        "# Copy guard baseline: clones and duplicated lines may only go down.",
        "# Raise a count only for a deliberate kept copy in the same PR, with a Cost: line in the PR body.",
        "# Regenerate after a dedup with: sh scripts/jscpd-check.sh --baseline",
    ]
    with open(baseline_path, "w", encoding="utf-8") as handle:
        handle.write("\n".join(header + keep + [f"clones {clones}", f"duplicated_lines {lines}"]) + "\n")
    print(f"jscpd-check: wrote {baseline_path} with {clones} clones and {lines} duplicated lines")
    sys.exit(0)

counts = {}
with open(baseline_path, encoding="utf-8") as handle:
    for raw in handle:
        parts = raw.strip().split()
        if len(parts) == 2 and parts[1].isdigit():
            counts[parts[0]] = int(parts[1])
if "clones" not in counts or "duplicated_lines" not in counts:
    print(f"jscpd-check: {baseline_path} needs clones and duplicated_lines lines", file=sys.stderr)
    sys.exit(1)
base_clones = counts["clones"]
base_lines = counts["duplicated_lines"]

if clones > base_clones or lines > base_lines:
    if clones > base_clones:
        print(f"jscpd-check: clones {clones}, above the baseline of {base_clones} (+{clones - base_clones})", file=sys.stderr)
    if lines > base_lines:
        print(f"jscpd-check: duplicated lines {lines}, above the baseline of {base_lines} (+{lines - base_lines})", file=sys.stderr)
    print("jscpd-check: copies in this run:", file=sys.stderr)
    for item in sorted(report["duplicates"], key=lambda d: (d["firstFile"]["name"], d["firstFile"]["start"], d["secondFile"]["name"], d["secondFile"]["start"])):
        first = item["firstFile"]
        second = item["secondFile"]
        first_name = first["name"]
        second_name = second["name"]
        first_start = first["start"]
        first_end = first["end"]
        second_start = second["start"]
        second_end = second["end"]
        item_lines = item["lines"]
        print(f"  {first_name}:{first_start}-{first_end} <-> {second_name}:{second_start}-{second_end} ({item_lines} lines)", file=sys.stderr)
    print(f"jscpd-check: remove the new copy, or raise {baseline_path} in the same PR with a Cost: line", file=sys.stderr)
    sys.exit(1)
if clones < base_clones or lines < base_lines:
    print(f"jscpd-check: clones {clones} and duplicated lines {lines} are below the baseline {base_clones}/{base_lines}; lower {baseline_path}")
print(f"jscpd-check: {clones} clones, {lines} duplicated lines, within the baseline")
' "$tmp/jscpd-report.json" "$baseline" "$write"
