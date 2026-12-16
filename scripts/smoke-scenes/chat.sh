#!/bin/sh
# One chat thread with a stand-in reply holding Rust, TypeScript and prototype fences.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

folder=$tmp/scene-chat
mkdir -p "$folder"
project=$("$binary" --json project add "$folder" | json_get project.id)
thread=$("$binary" --json thread run --project-id "$project" --program opencode --link acp \
  --environment project-default --title "Fence reply" --prompt fences | json_get thread.id)
show_thread "$thread"
wait_snapshot "the fence reply" "Prototype frame"
require_snapshot "the Rust fence" "pub fn greet"
require_snapshot "the TypeScript fence" "export function greet"
require_snapshot "the prototype fence" "Prototype frame"
