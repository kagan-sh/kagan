#!/bin/sh
# Refuses a doc comment on a private item, a narrative comment, an ast-grep-ignore with no reason,
# and a //! on a private module. Keeps each file's comment count at or below .config/comment-baseline.txt.
# --staged checks the index, as the commit will have it. --counts prints the counts for the baseline.
# --base <ref> also refuses a baseline number above the base's.
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$root"

mode=tree
out=check
base=
while [ $# -gt 0 ]; do
  case $1 in
    --staged) mode=index; shift ;;
    --counts) out=counts; shift ;;
    --base)
      if [ $# -lt 2 ]; then
        echo "comment-check: usage: comment-check.sh [--staged | --counts | --base <ref>]" >&2
        exit 2
      fi
      base=$2
      shift 2
      ;;
    *)
      echo "comment-check: usage: comment-check.sh [--staged | --counts | --base <ref>]" >&2
      exit 2
      ;;
  esac
done
if [ -n "$base" ] && ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
  echo "comment-check: base $base is not a commit" >&2
  exit 1
fi

want=$(cat scripts/ast-grep-version)
if ! got=$(ast-grep --version 2>/dev/null); then
  echo "comment-check: need ast-grep $want: cargo install ast-grep --version $want --locked" >&2
  exit 1
fi
if [ "$got" != "ast-grep $want" ]; then
  echo "comment-check: need ast-grep $want, found $got: cargo install ast-grep --version $want --locked" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf -- "${tmp:?}"' EXIT

show() {
  if [ "$mode" = index ]; then git show ":$1"; else cat -- "$1"; fi
}
exists() {
  if [ "$mode" = index ]; then git cat-file -e ":$1" 2>/dev/null; else [ -f "$1" ]; fi
}

if [ "$mode" = index ]; then
  listed=$(git diff --cached --name-only --diff-filter=ACMR -- '*.rs')
else
  listed=$(find crates -type f -name '*.rs')
fi
# The product-file filter of scripts/size-budget.sh, copied as it is there.
printf '%s\n' "$listed" | awk -F/ '
  $1 == "crates" {
    name = $NF
    if (name == "tests.rs" || name ~ /_test\.rs$/) next
    for (i = 2; i < NF; i++) if ($i == "tests" || $i == "target") next
    print
  }
' | sort > "$tmp/files"

if [ ! -s "$tmp/files" ]; then
  [ "$out" = counts ] || echo "comment-check: 0 product files, 0 comments, within the baseline"
  exit 0
fi

while IFS= read -r f; do
  mkdir -p "$tmp/src/${f%/*}"
  show "$f" > "$tmp/src/$f"
done < "$tmp/files"

set +e
ast-grep scan -c .config/sgconfig.yml --json=stream "$tmp/src" > "$tmp/hits" 2> "$tmp/err"
rc=$?
set -e
if [ "$rc" -gt 1 ] || { [ -s "$tmp/err" ] && ! grep -q 'error(s) found' "$tmp/err"; }; then
  cat "$tmp/err" >&2
  echo "comment-check: ast-grep could not scan" >&2
  exit 1
fi

awk -v pre="$tmp/src/" '
  {
    file = ""; rule = ""; msg = ""; line = 0
    if (match($0, /,"file":"[^"]*"/)) file = substr($0, RSTART + 9, RLENGTH - 10)
    if (match($0, /,"language":"Rust","ruleId":"[^"]*"/)) rule = substr($0, RSTART + 29, RLENGTH - 30)
    if (match($0, /,"message":"[^"]*"/)) msg = substr($0, RSTART + 12, RLENGTH - 13)
    if (match($0, /"start":\{"line":[0-9]+/)) line = substr($0, RSTART + 16, RLENGTH - 16) + 1
    if (index(file, pre) == 1) file = substr(file, length(pre) + 1)
    if (rule == "comment") count[file]++
    else print file ":" line ": " msg " (" rule ")" >> "/dev/stderr"
  }
  END { for (f in count) print f, count[f] }
' "$tmp/hits" 2> "$tmp/fails" | sort > "$tmp/counts"

if [ "$out" = counts ]; then
  cat "$tmp/counts"
  exit 0
fi

show .config/comment-baseline.txt > "$tmp/base" 2>/dev/null || : > "$tmp/base"
awk '
  FILENAME == ARGV[1] { base[$1] = $2; next }
  {
    allowed = ($1 in base) ? base[$1] : 0
    if ($2 + 0 > allowed + 0)
      print $1 ": " $2 " comments, above its baseline of " allowed " (comment-check)"
  }
' "$tmp/base" "$tmp/counts" >> "$tmp/fails"

if [ -n "$base" ] && git cat-file -e "$base:.config/comment-baseline.txt" 2>/dev/null; then
  git show "$base:.config/comment-baseline.txt" > "$tmp/base-baseline"
  git ls-tree -r --name-only "$base" -- crates > "$tmp/base-files"
  awk '
    FILENAME == ARGV[1] { base[$1] = $2; next }
    FILENAME == ARGV[2] { existed[$0] = 1; next }
    ($1 in base) && $2 + 0 > base[$1] + 0 {
      print $1 ": baseline " $2 ", above the base of " base[$1] " (comment-check --base)"
    }
    !($1 in base) && ($1 in existed) && $2 + 0 > 0 {
      print $1 ": baseline " $2 ", above the base of 0 (comment-check --base)"
    }
  ' "$tmp/base-baseline" "$tmp/base-files" "$tmp/base" >> "$tmp/fails"
fi

# A //! doc is allowed in a crate root, or in a module the parent declares pub or pub(crate).
inner_ok() {
  case $1 in
    crates/*/src/lib.rs | crates/*/src/main.rs | crates/*/src/bin/*.rs | crates/*/build.rs) return 0 ;;
  esac
  dir=${1%/*}
  case $1 in
    */mod.rs) name=${dir##*/}; dir=${dir%/*} ;;
    *) name=${1##*/}; name=${name%.rs} ;;
  esac
  found=0
  for cand in "$dir.rs" "$dir/mod.rs" "$dir/lib.rs" "$dir/main.rs"; do
    exists "$cand" || continue
    decl=$(show "$cand" | grep -E "^[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?mod[[:space:]]+$name[[:space:]]*[;{]" || true)
    [ -n "$decl" ] || continue
    found=1
    if printf '%s\n' "$decl" | grep -qE '^[[:space:]]*pub(\(crate\))?[[:space:]]'; then return 0; fi
  done
  [ "$found" = 1 ] && return 1
  echo "$1: no module declaration found for this file; check its //! by hand" >> "$tmp/fails"
  return 1
}
while IFS= read -r f; do
  grep -n 'ast-grep-ignore' "$tmp/src/$f" | grep -Ev '^[0-9]+:[[:space:]]*// ast-grep-ignore: [a-z-]+(, ?[a-z-]+)* -- [^[:space:]]' | awk -v f="$f" -F: '{ print f ":" $1 ": ast-grep-ignore must be its own // line with rules and a reason after -- (bare-ignore)" }' >> "$tmp/fails"
  grep -q '^[[:space:]]*//!' "$tmp/src/$f" || continue
  inner_ok "$f" && continue
  grep -n '^[[:space:]]*//!' "$tmp/src/$f" | awk -v f="$f" -F: '{ print f ":" $1 ": //! doc on a private module; make it // or make the module pub(crate) (inner-doc)" }' >> "$tmp/fails"
done < "$tmp/files"

if [ -s "$tmp/fails" ]; then
  sort "$tmp/fails" >&2
  exit 1
fi
echo "comment-check: $(wc -l < "$tmp/files" | tr -d '[:space:]') product files, $(awk '{ n += $2 } END { print n + 0 }' "$tmp/counts") comments, within the baseline"
