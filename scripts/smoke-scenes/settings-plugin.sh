#!/bin/sh
# Settings open on the schedule example's plugin settings page.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

if [ "${SMOKE_SCENE_PHASE:-}" = "seed" ]; then
  # The app has no non-interactive install/approve path, so this isolated scene writes the row
  # directly and bypasses the approval dialog on purpose. Keep the grant and text_hash shape in
  # step with Grant::of and agent_text::hash in crates/plugins/src/authoring/manifest.
  "$py" - "$root/examples/plugins/schedule" "$tmp/data/kagan.sqlite3" <<'PY'
import hashlib
import json
import sqlite3
import sys
from pathlib import Path

folder = Path(sys.argv[1]).resolve()
db_path = Path(sys.argv[2])
if not db_path.is_file():
    raise SystemExit(f"smoke: no kagan database at {db_path}")
manifest = json.loads((folder / "kagan.json").read_text(encoding="utf-8"))
if manifest.get("skills") or manifest.get("tools") or manifest.get("cli"):
    raise SystemExit("smoke: settings-plugin seed needs agent_text::hash for skills, tools and cli")
instructions = manifest.get("instructions")
text_hash = None
if instructions is not None:
    digest = hashlib.sha256(b"instructions\0")
    digest.update(instructions.encode("utf-8"))
    text_hash = digest.hexdigest()
settings = manifest.get("settings") or {}
folders = {
    key: setting.get("title", key)
    for key, setting in settings.items()
    if isinstance(setting, dict) and setting.get("type") == "folder"
}
ui = manifest.get("ui") or {}
panels = ui.get("panels") or []
status = ui.get("status") or None
status_command = None
if status and status.get("command"):
    for command in manifest.get("commands") or []:
        if command.get("id") == status["command"]:
            status_command = {
                "id": command["id"],
                "title": command.get("title", command["id"]),
            }
            break
grant = {
    "powers": manifest.get("powers") or {},
    "folders": folders,
    "paths": {},
    "page_store": any(bool(panel.get("store")) for panel in panels),
    "instruct": bool(manifest.get("instruct", False)),
    "skills": bool(manifest.get("skills") or []),
    "schedules": {
        schedule["id"]: schedule["every"]
        for schedule in manifest.get("schedules") or []
    },
    "status": status.get("title") if status else None,
    "status_command": status_command,
    "tools": [],
    "text_hash": text_hash,
}
db = sqlite3.connect(db_path)
db.execute(
    "INSERT OR REPLACE INTO plugins "
    "(id, root, source, commit_id, enabled, approved, skills) "
    "VALUES (?, ?, ?, NULL, 1, ?, '[]')",
    (manifest["id"], str(folder), str(folder), json.dumps(grant)),
)
db.commit()
db.close()
PY
  exit 0
fi

"$binary" settings open >/dev/null
wait_snapshot "the Schedule settings section" "settings-section-plugin-dev.kagan.schedule"
"$binary" ui click "settings-section-plugin-dev.kagan.schedule" >/dev/null
wait_snapshot "the Schedule settings page" "settings-group-plugin-dev.kagan.schedule"
wait_snapshot "the Run now action" "setting-row-plugin-action-dev.kagan.schedule/run"
wait_snapshot "the Run now button" "plugin-action-dev.kagan.schedule/run"
