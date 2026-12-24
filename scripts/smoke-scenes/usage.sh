#!/bin/sh
# OpenCode Go usage rows with a stand-in opencode.ai reply.
set -eu
. "$(CDPATH= cd -- "$(dirname "$0")" && pwd)/common.sh"

port=47833
"$py" - "$port" <<'PY' &
import datetime
import http.server
import json
import sys


def reset(delta):
    return (datetime.datetime.now(datetime.timezone.utc) + delta).strftime(
        "%Y-%m-%dT%H:%M:%SZ"
    )


reply = {
    "usage": {
        "rolling": {"status": "ok", "percent": 40, "resetsAt": reset(datetime.timedelta(hours=3))},
        "weekly": {"status": "rate-limited", "percent": 18, "resetsAt": reset(datetime.timedelta(days=5))},
        "monthly": {"status": "ok", "percent": 7, "resetsAt": reset(datetime.timedelta(days=29, hours=23))},
    }
}


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = json.dumps(reply).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
PY
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT

i=0
while ! "$py" -c '
import socket
import sys

s = socket.socket()
s.settimeout(0.2)
sys.exit(0 if s.connect_ex(("127.0.0.1", int(sys.argv[1]))) == 0 else 1)
' "$port"; do
  kill -0 "$server" 2>/dev/null || {
    echo "smoke: usage: the stand-in opencode.ai server could not listen" >&2
    exit 1
  }
  [ "$i" -lt 20 ] || {
    echo "smoke: usage: the stand-in opencode.ai server did not answer" >&2
    exit 1
  }
  i=$((i + 1))
  sleep 0.25
done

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
    "expires": 4102444800000,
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
wait_snapshot "the OpenCode account" "usage-account-OpenCode"
wait_snapshot "the OpenCode limit row" "usage-limit-opencode-0"
require_snapshot "the OpenCode plan" "usage-limit-opencode-2"
