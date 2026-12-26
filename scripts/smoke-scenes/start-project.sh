#!/bin/sh
# New thread with the project picker card open over seven projects.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

for name in apm-betterlife-frontend awesome-algorand with-projections vocodr vocodr-landing vocodr-film tinybrain; do
  folder=$tmp/scene-start-project/$name
  mkdir -p "$folder"
  "$binary" --json project add "$folder" >/dev/null
done
wait_snapshot "the Personal project row" "project-personal"
"$binary" ui click project-personal >/dev/null
wait_snapshot "the Personal new thread form" "start-project"
"$binary" ui click sidebar-new-thread >/dev/null
wait_snapshot "the new thread form" "start-project"
"$binary" ui click start-project >/dev/null
wait_snapshot "the project picker card" "start-project-popover"
wait_snapshot "the search field" "project-pick-search"
require_snapshot "the project rows" "start-project-pick-personal" "project-pick-search"
