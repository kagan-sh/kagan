#!/bin/sh
# Product Rust per-file ceilings, allow_expect markers and no dead_code allow or expect.
# --base <ref> compares product Rust with the base and prints the Cost line when it grows.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

base=
while [ $# -gt 0 ]; do
  case $1 in
    --base)
      if [ $# -lt 2 ]; then
        echo "size-budget: usage: size-budget.sh [--base <ref>]" >&2
        exit 2
      fi
      base=$2
      shift 2
      ;;
    *)
      echo "size-budget: usage: size-budget.sh [--base <ref>]" >&2
      exit 2
      ;;
  esac
done

if [ -n "$base" ] && ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
  echo "size-budget: base $base is not a commit" >&2
  exit 1
fi

budget=.config/size-budget.txt
if [ ! -f "$budget" ]; then
  echo "size-budget: missing $budget" >&2
  exit 1
fi

tmp=$(mktemp -d)
files=$tmp/files
counts=$tmp/counts
fails=$tmp/fails
markers=$tmp/markers
vendor_files=$tmp/vendor_files
base_total_file=$tmp/base_total
trap 'rm -rf -- "${tmp:?}"' EXIT

product_filter='$1 == "crates" {
  name = $NF
  if (name == "tests.rs" || name ~ /_test\.rs$/) next
  for (i = 2; i < NF; i++) if ($i == "tests" || $i == "target") next
  print
}'

find crates -type f -name '*.rs' | awk -F/ "$product_filter" | sort > "$files"

while IFS= read -r path; do
  [ -n "$path" ] || continue
  lines=$(wc -l < "$path" | tr -d '[:space:]')
  printf '%s %s\n' "$path" "$lines"
done < "$files" > "$counts"

find vendor -type f -name '*.rs' 2>/dev/null | awk -F/ '
  $1 == "vendor" {
    name = $NF
    if (name == "tests.rs" || name ~ /_test\.rs$/) next
    for (i = 2; i < NF; i++) if ($i == "tests" || $i == "target") next
    print
  }
' | sort > "$vendor_files"

vendor_total=0
while IFS= read -r path; do
  [ -n "$path" ] || continue
  lines=$(wc -l < "$path" | tr -d '[:space:]')
  vendor_total=$((vendor_total + lines))
done < "$vendor_files"

marker_total=0
while IFS= read -r path; do
  [ -n "$path" ] || continue
  n=$(grep -cE '#!?\[(allow|expect)\(' "$path") || [ $? -eq 1 ]
  marker_total=$((marker_total + n))
done < "$files"
printf '%s\n' "$marker_total" > "$markers"

if [ -n "$base" ]; then
  git ls-tree -r --name-only "$base" -- crates | awk -F/ '$NF ~ /\.rs$/ && '"$product_filter" |
    while IFS= read -r path; do
      [ -n "$path" ] || continue
      git show "$base:$path" | wc -l
    done | awk '{ s += $1 } END { printf "%d\n", s + 0 }' > "$base_total_file"
fi

awk -v counts="$counts" -v markers="$markers" -v budget="$budget" -v fails="$fails" \
  -v vendor_total="$vendor_total" -v base_total_file="$base_total_file" -v has_base="${base:+1}" '
function bad(msg) {
  print msg >> fails
  failed = 1
}
function num(s) {
  return s ~ /^[0-9]+$/
}
BEGIN {
  total = 0
  failed = 0
  while ((getline line < counts) > 0) {
    split(line, f, " ")
    count[f[1]] = f[2]
    total += f[2]
  }
  close(counts)
  if ((getline marker_count < markers) <= 0 || !num(marker_count))
    bad("size-budget: missing marker count from " markers)
  close(markers)
  if (has_base) {
    if ((getline base_total < base_total_file) <= 0 || !num(base_total))
      bad("size-budget: missing base count from " base_total_file)
    close(base_total_file)
  }
}
/^#/ || NF == 0 { next }
$1 == "target" { target = $2; next }
$1 == "allow_expect" { marker_ceiling = $2; next }
$1 == "vendor_ceiling" { vendor_ceiling = $2; next }
NF == 2 && num($2) { cap[$1] = $2; next }
{ bad("size-budget: bad line in " budget ": " $0) }
END {
  if (!num(target))
    bad("size-budget: " budget " needs a \"target <lines>\" line")

  if (!num(vendor_ceiling))
    bad("size-budget: " budget " needs a \"vendor_ceiling <lines>\" line")
  else if (vendor_total + 0 > vendor_ceiling + 0)
    bad("size-budget: vendor Rust is " vendor_total " lines, above the ceiling of " vendor_ceiling)

  if (!num(marker_ceiling))
    bad("size-budget: " budget " needs an \"allow_expect <count>\" ceiling")
  else if (marker_count + 0 > marker_ceiling + 0)
    bad("size-budget: product Rust has " marker_count " #[allow]/#[expect] markers, above the ceiling of " marker_ceiling)

  for (path in count) {
    n = count[path] + 0
    if (path in cap) {
      c = cap[path] + 0
      if (n > c)
        bad("size-budget: " path " is " n " lines, above its ceiling of " c)
    } else if (n > 600)
      bad("size-budget: " path " is " n " lines; unlisted product files must stay at 600 or fewer")
  }
  for (path in cap)
    if (!(path in count))
      bad("size-budget: " path " is listed in " budget " but is not a product file; remove it")

  if (!failed) {
    if (has_base) {
      d = total - base_total
      sign = d >= 0 ? "+" : ""
      printf "size-budget: base %d, now %d (%s%d)\n", base_total, total, sign, d
      if (d > 0)
        printf "Cost: product Rust went from main\x27s %d to %d (+%d).\n", base_total, total, d
    } else {
      print "size-budget: " total " product lines"
    }
    print "size-budget: " vendor_total " vendor lines, within the ceiling of " vendor_ceiling " (" vendor_ceiling - vendor_total " to spare)"
  }
}
' "$budget"

dead=$(git grep -nE '#!?\[(cfg_attr\(.*, *)?(allow|expect)\(([^)]*[^A-Za-z_])?dead_code' -- 'crates/*.rs' || true)
if [ -n "$dead" ]; then
  printf '%s\n' "$dead" | sed 's/^/size-budget: dead_code allow or expect; delete the dead item instead: /' >> "$fails"
fi

if [ -s "$fails" ]; then
  sort "$fails" >&2
  exit 1
fi
