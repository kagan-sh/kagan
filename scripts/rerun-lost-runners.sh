#!/bin/sh
# Decides which rerun request recovers jobs GitHub cancelled before a runner acquired them.
set -eu

RUN_ID=${RUN_ID:-?}
ATTEMPT=${ATTEMPT:-?}
JQ_JOBS='.jobs[] | [.id, (.name // ""), (.conclusion // ""), (((.steps // []) | length) | tostring), ((.check_run_url // "") | split("/") | last)] | @tsv'

jobs_tsv() {
  jq -r "$JQ_JOBS" "$1"
}

# A cancelled job with no steps never started. Its check-run note tells a dropped runner from a
# job cancelled by hand.
decide() {
  rows=$1
  notes=${2:-/dev/null}
  action=none
  target=
  lost=0
  real=0
  ids=
  first=
  while IFS="$(printf '\t')" read -r id name conclusion steps check; do
    [ -n "$id" ] || continue
    case "$conclusion" in
      success | skipped | neutral) continue ;;
    esac
    note=
    if [ "$conclusion" = cancelled ] && [ "$steps" -eq 0 ]; then
      note=$(awk -F '\t' -v id="$check" '$1 == id { print $2; exit }' "$notes" 2>/dev/null || true)
    fi
    case "$note" in
      *"not acquired by Runner"*)
        lost=$((lost + 1))
        ids="${ids:+$ids }$id"
        [ -n "$first" ] || first=$id
        ;;
      *)
        # The linux/macos/windows gate jobs fail only on their needs results; a lost job explains them.
        if [ "$conclusion" = failure ]; then
          case "$name" in
            linux | macos | windows) continue ;;
          esac
        fi
        real=$((real + 1))
        ;;
    esac
  done < "$rows"
  if [ "$lost" -eq 0 ]; then
    echo "run $RUN_ID attempt $ATTEMPT: no lost runner"
  elif [ "$real" -eq 0 ]; then
    action=rerun-failed-jobs
    echo "run $RUN_ID attempt $ATTEMPT: jobs $ids were never acquired; rerunning the run (rerun-failed-jobs)"
  else
    action=rerun-job
    target=$first
    echo "run $RUN_ID attempt $ATTEMPT: job $first was never acquired; rerunning one of $lost lost jobs (rerun-job)"
  fi
}

rerun() {
  if ! out=$(gh api -X POST "$1" 2>&1 >/dev/null); then
    case "$out" in
      *"already running"*)
        echo "run $RUN_ID attempt $ATTEMPT: already running"
        ;;
      *)
        printf '%s\n' "$out" >&2
        return 1
        ;;
    esac
  fi
}

live() {
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' 0 HUP INT TERM
  gh api --paginate "repos/$GH_REPO/actions/runs/$RUN_ID/jobs?per_page=100" --jq "$JQ_JOBS" > "$tmp/jobs.tsv"
  : > "$tmp/notes.tsv"
  while IFS="$(printf '\t')" read -r id name conclusion steps check; do
    [ -n "$id" ] || continue
    if [ "$conclusion" = cancelled ] && [ "$steps" -eq 0 ]; then
      note=$(gh api "repos/$GH_REPO/check-runs/$check/annotations" --jq '[.[].message] | join(" ")' 2>/dev/null || true)
      printf '%s\t%s\n' "$check" "$note" >> "$tmp/notes.tsv"
    fi
  done < "$tmp/jobs.tsv"
  decide "$tmp/jobs.tsv" "$tmp/notes.tsv"
  case "$action" in
    rerun-failed-jobs) rerun "repos/$GH_REPO/actions/runs/$RUN_ID/rerun-failed-jobs" ;;
    rerun-job) rerun "repos/$GH_REPO/actions/jobs/$target/rerun" ;;
  esac
}

selftest() {
  RUN_ID=selftest
  ATTEMPT=1
  d=$(mktemp -d)
  trap 'rm -rf "$d"' 0 HUP INT TERM
  cat > "$d/two.json" <<'JSON'
{"jobs":[
  {"id":101,"name":"scope","conclusion":"success","steps":[{"name":"build"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/101"},
  {"id":102,"name":"mutants","conclusion":"skipped","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/102"},
  {"id":103,"name":"macos-clippy","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/103"},
  {"id":104,"name":"macos-build","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/104"}
]}
JSON
  cat > "$d/aggregates.json" <<'JSON'
{"jobs":[
  {"id":103,"name":"macos-clippy","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/103"},
  {"id":104,"name":"macos-build","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/104"},
  {"id":107,"name":"macos","conclusion":"failure","steps":[{"name":"Run for result in $RESULTS","conclusion":"failure"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/107"},
  {"id":108,"name":"windows","conclusion":"failure","steps":[{"name":"Run for result in $RESULTS","conclusion":"failure"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/108"}
]}
JSON
  cat > "$d/mixed.json" <<'JSON'
{"jobs":[
  {"id":103,"name":"macos-clippy","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/103"},
  {"id":105,"name":"macos-tests (2)","conclusion":"failure","steps":[{"name":"Tests","conclusion":"failure"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/105"},
  {"id":107,"name":"macos","conclusion":"failure","steps":[{"name":"Run for result in $RESULTS","conclusion":"failure"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/107"}
]}
JSON
  cat > "$d/none.json" <<'JSON'
{"jobs":[
  {"id":101,"name":"scope","conclusion":"success","steps":[{"name":"build"}],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/101"},
  {"id":106,"name":"macos-clippy","conclusion":"cancelled","steps":[],"check_run_url":"https://api.github.com/repos/kagan-sh/kagan/check-runs/106"}
]}
JSON
  printf '%s\t%s\n' \
    103 "The job was not acquired by Runner of type hosted even after multiple attempts" \
    104 "The job was not acquired by Runner of type hosted even after multiple attempts" > "$d/lost.notes"
  printf '%s\t%s\n' \
    103 "The job was not acquired by Runner of type hosted even after multiple attempts" \
    106 "Cancelled by user" > "$d/none.notes"

  expect() {
    label=$1 want_action=$2 want_target=$3 want_lost=$4 jobs=$5 notes=$6
    jobs_tsv "$jobs" > "$d/rows"
    decide "$d/rows" "$notes" > "$d/out"
    if [ "$action" != "$want_action" ] || [ "$target" != "$want_target" ] || [ "$lost" -ne "$want_lost" ]; then
      echo "selftest failed: $label: action=$action target=$target lost=$lost" >&2
      exit 1
    fi
    printf '%s: %s\n' "$label" "$(cat "$d/out")"
  }

  expect "two lost jobs only" rerun-failed-jobs "" 2 "$d/two.json" "$d/lost.notes"
  expect "two lost + failed aggregates" rerun-failed-jobs "" 2 "$d/aggregates.json" "$d/lost.notes"
  expect "one lost + real failure + failed aggregate" rerun-job 103 1 "$d/mixed.json" "$d/lost.notes"
  expect "no lost jobs" none "" 0 "$d/none.json" "$d/none.notes"
  echo "selftest: ok"
}

case ${1:-} in
  --selftest) selftest ;;
  --dry-run)
    [ $# -eq 2 ] || [ $# -eq 3 ] || { echo "usage: $0 [--selftest | --dry-run JOBS_JSON [NOTES_TSV]]" >&2; exit 2; }
    rows=$(mktemp)
    trap 'rm -f "$rows"' 0 HUP INT TERM
    jobs_tsv "$2" > "$rows"
    decide "$rows" "${3:-/dev/null}"
    ;;
  *) live ;;
esac
