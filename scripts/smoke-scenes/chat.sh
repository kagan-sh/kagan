#!/bin/sh
# One chat thread with a stand-in reply holding Rust, TypeScript and prototype fences.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

folder=$tmp/scene-chat
mkdir -p "$folder"
# The offscreen window can grow, so all three fences sit in one capture; a visible window keeps
# its own size.
if [ "${SMOKE_VISIBLE:-0}" != 1 ]; then
  "$binary" ui resize 1120 1100 >/dev/null || {
    echo "smoke: chat: could not grow the offscreen window" >&2
    exit 1
  }
fi
project=$("$binary" --json project add "$folder" | json_get project.id)
thread=$("$binary" --json thread run --project-id "$project" --program opencode --link acp \
  --environment project-default --title "Fence reply" --prompt fences | json_get thread.id)
show_thread "$thread"

check_chat() {
  "$py" - "$tmp/scene-snapshot.json" <<'PY'
import json
import sys

elements = json.load(open(sys.argv[1], encoding="utf-8"))["ui"]["elements"]
by_id = {element["id"]: element for element in elements}
transcript = by_id.get('Name("chat-transcript")')
if transcript is None:
    raise SystemExit("smoke: chat has no transcript")
frame = transcript["bounds"]

def inside(bounds):
    return (
        bounds["x"] >= frame["x"]
        and bounds["y"] >= frame["y"]
        and bounds["x"] + bounds["width"] <= frame["x"] + frame["width"] + 0.5
        and bounds["y"] + bounds["height"] <= frame["y"] + frame["height"] + 0.5
    )

blocks = [
    element
    for element in elements
    if element["id"].startswith('Name("chat-message-md-')
    and "-codeblock-copy-" in element["id"]
    and element.get("role") == "Button"
    and element.get("label") == "Copy code"
]
blocks.sort(key=lambda element: int(element["id"].rsplit("-", 1)[1].split('"')[0]))
if len(blocks) != 2:
    raise SystemExit(f"smoke: chat: expected 2 rendered code fences, got {len(blocks)}")
for index, block in enumerate(blocks):
    if block.get("visible") is not True or not inside(block["bounds"]):
        raise SystemExit(
            f"smoke: chat: code fence {index} is not fully in view: "
            f"{block['id']} visible={block.get('visible')} bounds={block['bounds']}"
        )
prototypes = [
    element
    for element in elements
    if element["id"].startswith('Name("chat-prototype-')
    and element.get("role") == "Document"
    and element.get("label") == "Prototype"
]
if len(prototypes) != 1:
    raise SystemExit(f"smoke: chat: expected 1 rendered prototype fence, got {len(prototypes)}")
prototype = prototypes[0]
if prototype.get("visible") is not True or not inside(prototype["bounds"]):
    raise SystemExit(
        f"smoke: chat: prototype frame is not fully in view: "
        f"{prototype['id']} visible={prototype.get('visible')} bounds={prototype['bounds']}"
    )
page = by_id.get(prototype["id"][:-2] + '-page")')
if page is None or page.get("visible") is not True or not inside(page["bounds"]):
    raise SystemExit(f"smoke: chat: prototype page is missing or not in view")
PY
}

i=0
while :; do
  if "$binary" ui snapshot --json >"$tmp/scene-snapshot.json" 2>/dev/null && check_chat 2>/dev/null; then
    break
  fi
  [ "$i" -lt 40 ] || {
    check_chat || true
    echo "smoke: chat: the rendered fences were not in view" >&2
    exit 1
  }
  i=$((i + 1))
  sleep 0.25
done
wait_pixels "the prototype fence"
