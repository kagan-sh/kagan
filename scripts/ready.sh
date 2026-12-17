#!/bin/sh
# The non-compiling checks in one list: pre-push runs this with --no-jscpd, and a builder runs it
# plain before READY. Prints one line per check and READY <sha> <n>/<n> when all pass.
set -eu

cd "$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)"

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_COMMON_DIR \
  GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_QUARANTINE_PATH \
  GIT_NAMESPACE
unset KG_PROJECT_ID KG_THREAD_ID

no_jscpd=0
base=
body=
while [ $# -gt 0 ]; do
  case $1 in
    --no-jscpd) no_jscpd=1; shift ;;
    --base)
      if [ $# -lt 2 ]; then
        echo "ready: usage: ready.sh [--no-jscpd] [--base <ref>] [body-file]" >&2
        exit 2
      fi
      base=$2
      shift 2
      ;;
    -*)
      echo "ready: usage: ready.sh [--no-jscpd] [--base <ref>] [body-file]" >&2
      exit 2
      ;;
    *)
      if [ -n "$body" ]; then
        echo "ready: usage: ready.sh [--no-jscpd] [--base <ref>] [body-file]" >&2
        exit 2
      fi
      body=$1
      shift
      ;;
  esac
done
if [ -n "$body" ] && [ ! -f "$body" ]; then
  echo "ready: missing body file $body" >&2
  exit 1
fi

need() {
  name=$1
  want=$2
  install=$3
  have=
  if command -v "$name" >/dev/null 2>&1; then
    have=$("$name" --version 2>/dev/null | awk '{ print $NF }') || have=
  fi
  if [ "$have" != "$want" ]; then
    echo "ready: need $name $want, found ${have:-none}: $install" >&2
    exit 1
  fi
}

typos_want=$(tr -d '[:space:]' < scripts/typos-version)
need typos "$typos_want" "cargo install typos-cli --version $typos_want --locked"
ast_grep_want=$(tr -d '[:space:]' < scripts/ast-grep-version)
need ast-grep "$ast_grep_want" "cargo install ast-grep --version $ast_grep_want --locked"
if [ "$no_jscpd" -eq 0 ]; then
  jscpd_want=$(tr -d '[:space:]' < scripts/jscpd-version)
  need jscpd "$jscpd_want" "npm install -g jscpd@$jscpd_want"
fi

if [ -z "$base" ]; then
  if ! main=$(git rev-parse --verify --quiet origin/main); then
    echo "ready: origin/main is missing. Fetch it, then run again." >&2
    exit 1
  fi
  base=$(git merge-base "$main" HEAD) || base=$main
fi
if ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
  echo "ready: base $base is not a commit" >&2
  exit 1
fi

files=$(git diff --name-only "$base" HEAD)
scope=$(printf '%s\n' "$files" | sh scripts/ci-changes.sh)
skip=0
printf '%s\n' "$scope" | grep -qx skip && skip=1 || true

tmp=$(mktemp -d)
trap 'rm -rf -- "${tmp:?}"' EXIT
total=0
passed=0
bad=0

run() {
  name=$1
  shift
  total=$((total + 1))
  if "$@" >"$tmp/$name.log" 2>&1; then
    passed=$((passed + 1))
    echo "ok   $name"
  else
    echo "FAIL $name"
    sed 's/^/     /' "$tmp/$name.log" >&2
    bad=1
  fi
}

run typos typos --config .config/typos.toml
run glossary sh scripts/glossary-check.sh
run leftover sh scripts/leftover-check.sh
run test-env sh scripts/test-env-check.sh
run comments sh scripts/comment-check.sh --base "$base"

if [ "$skip" -eq 1 ]; then
  echo "skip rust checks (docs-only diff)"
else
  if [ "$no_jscpd" -eq 0 ]; then
    run jscpd jscpd --config .config/jscpd.json
  fi
  run size-budget sh scripts/size-budget.sh --base "$base"
  run crate-boundaries sh scripts/crate-boundaries.sh
  run notices sh scripts/notices-check.sh
  run view-colors sh scripts/view-colors.sh
  run wincheck python3 -I scripts/wincheck.py . "$base"
  run fmt cargo fmt --check
fi

if [ -n "$body" ]; then
  cost=
  if [ -f "$tmp/size-budget.log" ]; then
    cost=$(grep '^Cost:' "$tmp/size-budget.log" || true)
  fi
  run body env SIZE_COST="$cost" sh scripts/pr-body-check.sh < "$body"
fi

if [ "$bad" -ne 0 ]; then
  echo "ready: $passed/$total checks passed" >&2
  exit 1
fi
echo "READY $(git rev-parse --short HEAD) $passed/$total"
