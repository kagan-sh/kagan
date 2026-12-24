#!/bin/sh
# OpenCode Go signed out with its sign-in door.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

"$py" - "$XDG_DATA_HOME/opencode" <<'PY'
import json
import sqlite3
import sys
from pathlib import Path

folder = Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
db = sqlite3.connect(folder / "opencode.db")
db.executescript(
    """
    CREATE TABLE migration (id TEXT PRIMARY KEY);
    CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT, value TEXT, active INTEGER, time_created INTEGER);
    """
)
db.execute("INSERT INTO migration (id) VALUES ('20260805200742_import_legacy_credentials')")
value = {
    "type": "oauth",
    "methodID": "device",
    "access": "scene-token",
    "expires": 1000000000000,
    "metadata": {
        "server": "https://opencode.ai/console",
        "accountID": "acct-1",
        "email": "person@example.test",
        "orgID": "org-1",
    },
}
db.execute(
    "INSERT INTO credential (id, integration_id, value, active, time_created) VALUES ('c1', 'opencode-go', ?, 1, 10)",
    (json.dumps(value),),
)
db.commit()
db.close()
PY

"$binary" ui click usage >/dev/null
wait_snapshot "the OpenCode signed-out row" "usage-signed-out-opencode"
require_snapshot "the OpenCode sign-in door" "usage-sign-in-opencode"
