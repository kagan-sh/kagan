#!/bin/sh
# A parent thread with two children, one archived.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

folder=$tmp/scene-threads
mkdir -p "$folder"
project=$("$binary" --json project add "$folder" | json_get project.id)
run() {
  "$binary" --json thread run --project-id "$project" --program "sleep 100000" \
    --environment project-default "$@"
}
parent=$(run --title "Parent task" | json_get thread.id)
child=$(run --title "Child kept" --parent-thread-id "$parent" | json_get thread.id)
archived=$(run --title "Child archived" --parent-thread-id "$parent" | json_get thread.id)
"$binary" thread archive "$archived" >/dev/null
wait_snapshot "the archived count" '"id":"Name(\"archived\")"'
show_thread "$parent"
wait_snapshot "the kept child" "thread-$child"
require_snapshot "the parent row" "thread-$parent"
require_snapshot "the kept child row" "thread-$child"
require_snapshot "the archived child" '"id":"Name(\"archived\")"'
