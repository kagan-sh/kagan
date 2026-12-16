#!/bin/sh
# Settings open on a plugin's settings page, with every examples/plugins/* preloaded.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

if [ "${SMOKE_SCENE_PHASE:-}" = "seed" ]; then
  # The app has no non-interactive install/approve path, so this isolated scene writes the rows
  # directly and bypasses the approval dialog on purpose. Keep the grant shape in step with
  # Grant::of in crates/plugins/src/authoring/manifest/grant.rs.
  "$py" - "$root/examples/plugins" "$tmp/data/kagan.sqlite3" <<'PY'
import json
import sqlite3
import sys
from pathlib import Path

root = Path(sys.argv[1]).resolve()
db_path = Path(sys.argv[2])
if not db_path.is_file():
    raise SystemExit(f"smoke: no kagan database at {db_path}")
plugins = sorted(p for p in root.iterdir() if (p / "kagan.json").is_file())
if not plugins:
    raise SystemExit(f"smoke: no example plugins in {root}")
db = sqlite3.connect(db_path)
for folder in plugins:
    manifest = json.loads((folder / "kagan.json").read_text(encoding="utf-8"))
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
    }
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
wait_snapshot "the Settings sections" "settings-section-installed"
section=$("$py" - "$tmp/scene-snapshot.json" <<'PY'
import json
import sys

for element in json.load(open(sys.argv[1], encoding="utf-8"))["ui"]["elements"]:
    name = element["id"]
    if name.startswith('Name("settings-section-plugin-') and element.get("visible") is True:
        print(name[len('Name("') : -2])
        break
PY
)
if [ -z "$section" ]; then
  echo "smoke: settings-plugin: no preloaded plugin has a settings page" >&2
  exit 1
fi
"$binary" ui click "$section" >/dev/null
wait_snapshot "the plugin settings" "settings-group-plugin-"
require_snapshot "the plugin settings row" "setting-row-"
