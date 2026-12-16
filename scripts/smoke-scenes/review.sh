#!/bin/sh
# A temp git repo with a branch commit touching .rs, .ts, .html and .toml, Review open.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_SYSTEM=/dev/null
export GIT_CONFIG_GLOBAL GIT_CONFIG_SYSTEM

repo=$tmp/scene-review/repo
mkdir -p "$repo/src"
git -C "$repo" init -q -b main
git -C "$repo" config user.name "Scene"
git -C "$repo" config user.email "scene@example.com"
printf 'fn main() {}\n' >"$repo/src/app.rs"
printf 'export const answer = 1;\n' >"$repo/src/app.ts"
printf '<!doctype html>\n<title>App</title>\n' >"$repo/index.html"
printf '[package]\nname = "app"\nversion = "0.1.0"\n' >"$repo/Cargo.toml"
git -C "$repo" add -A
git -C "$repo" commit -qm "base"
git -C "$repo" checkout -qb feat/review
printf 'pub fn greet(name: &str) -> String {\n    format!("hello {name}")\n}\n\nfn main() {\n    println!("{}", greet("world"));\n}\n' >"$repo/src/app.rs"
printf 'export function greet(name: string): string {\n  return `hello ${name}`;\n}\n' >"$repo/src/app.ts"
printf '<!doctype html>\n<title>Greeting</title>\n<main><h1>Hello</h1></main>\n' >"$repo/index.html"
printf '[package]\nname = "app"\nversion = "0.2.0"\nedition = "2021"\n' >"$repo/Cargo.toml"
git -C "$repo" add -A
git -C "$repo" commit -qm "Greet by name"

project=$("$binary" --json project add "$repo" | json_get project.id)
thread=$("$binary" --json thread run --project-id "$project" --program "sleep 100000" \
  --environment project-default --title "Greet by name" | json_get thread.id)
show_thread "$thread"

if ! "$binary" ui snapshot --json 2>/dev/null | grep -Fq '"id":"Name(\"right-sidebar\")"'; then
  "$binary" ui click right-sidebar-toggle >/dev/null
  wait_snapshot "the right sidebar" '"id":"Name(\"right-sidebar\")"'
fi
"$binary" ui click changes-header >/dev/null
wait_snapshot "the Changes tab" "changes-scope-branch"
"$binary" ui click changes-scope-branch >/dev/null
wait_snapshot "the branch changes" "change-src/app.rs"
"$binary" ui click changes-open-review >/dev/null
wait_snapshot "the review" "review-file-index.html"
"$binary" ui click review-file-src/app.rs >/dev/null
wait_label review-title "src/app.rs" "the Rust diff"
wait_value review-position "1 change" "the loaded Rust diff"
require_snapshot "the four changed files" "review-file-index.html" "review-file-Cargo.toml" \
  "review-file-src/app.ts" "review-file-src/app.rs"
