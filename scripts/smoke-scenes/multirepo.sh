#!/bin/sh
# A project folder holding three git repositories, two with changes, one with a worktree.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_SYSTEM=/dev/null
export GIT_CONFIG_GLOBAL GIT_CONFIG_SYSTEM

root=$tmp/scene-multirepo
project=$root/project
platform=$project/platform-api
web=$project/web-app
docs=$project/docs
wt=$root/worktrees/platform-api-fix-i18n
mkdir -p "$platform/src" "$web/src" "$docs"

git -C "$platform" init -q -b main
git -C "$platform" config user.name "Scene"
git -C "$platform" config user.email "scene@example.com"
printf 'export const title = "Kagan";\nexport const greeting = "Hello";\n' >"$platform/src/i18n.ts"
git -C "$platform" add -A
git -C "$platform" commit -qm "base"

git -C "$web" init -q -b main
git -C "$web" config user.name "Scene"
git -C "$web" config user.email "scene@example.com"
printf 'body { color: #111; }\n' >"$web/src/app.css"
git -C "$web" add -A
git -C "$web" commit -qm "base"
git -C "$web" checkout -qb polish

git -C "$docs" init -q -b main
git -C "$docs" config user.name "Scene"
git -C "$docs" config user.email "scene@example.com"
printf '# Docs\n' >"$docs/README.md"
git -C "$docs" add -A
git -C "$docs" commit -qm "base"

git -C "$platform" worktree add -q -b fix-i18n "$wt"
printf 'export const title = "Kagan";\nexport const greeting = "Hello, {name}";\n' >"$platform/src/i18n.ts"
printf 'body { color: #222; }\n' >"$web/src/app.css"
printf 'export const theme = "night";\n' >"$web/src/theme.ts"
printf 'export const greeting = "Hallo, {name}";\n' >"$wt/src/i18n.ts"
printf 'export const dictionary = { hello: "Hallo" };\n' >"$wt/src/de.ts"

project_id=$("$binary" --json project add "$project" | json_get project.id)
thread=$("$binary" --json thread run --project-id "$project_id" --program "sleep 100000" \
  --environment project-default --title "Multi repo changes" | json_get thread.id)
show_thread "$thread"

if ! "$binary" ui snapshot --json 2>/dev/null | grep -Fq '"id":"Name(\"right-sidebar\")"'; then
  "$binary" ui click right-sidebar-toggle >/dev/null
  wait_snapshot "the right sidebar" '"id":"Name(\"right-sidebar\")"'
fi
"$binary" ui click changes-header >/dev/null
wait_snapshot "the multi-repo Changes tab" "changes-repo-stats-platform-api"
wait_snapshot "a repository file row" "change-platform-api/src/i18n.ts"
require_snapshot "the repository sections and folded clean line" \
  "changes-repo-stats-web-app" "change-web-app/src/theme.ts" "changes-repos-clean" \
  "1 repo has no changes: docs"

"$binary" ui click changes-worktree-platform-api >/dev/null
wait_snapshot "the worktree menu" "changes-worktree-platform-api-1"
"$binary" ui click changes-worktree-platform-api-1 >/dev/null
wait_snapshot "the worktree changes" "change-platform-api/src/de.ts"
require_snapshot "the worktree chosen in one section" "changes-repo-stats-web-app" \
  "change-web-app/src/app.css"
