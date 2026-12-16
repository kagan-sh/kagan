#!/usr/bin/env python3
"""Replay a scripted ACP turn for an isolated kagan, with no real agent.

`kg thread run --link acp --program` starts this file, and the first word of each
prompt picks the script it replays. A script is a list of steps sent as
`session/update` notifications: a text chunk, a tool call, its end, and a pause.
`--script <file>` replays one JSON list of the same steps for every prompt.
A script that ends without `hold` ends the turn; `hold` leaves it open, as an
agent still working would.

`--fork` advertises the agent's own session/fork: it keeps each session's
person's messages in `--state <dir>` (a folder of its own, so a second process
forks or resumes the same history), sends each prompt's chunk with its message
id and the cursor before it, and answers session/fork with a new session id
holding the history before that cursor (or all of it without one) and
session/load by replaying the stored chunks and cursors.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import uuid
from pathlib import Path

SESSION = f"sess_{os.getpid()}"

STEPS = [
    {"tool": {"id": "call_1", "title": "Read src/lib.rs", "kind": "read"}},
    {"sleep": 0.4},
    {"tool_update": {"id": "call_1", "status": "completed"}},
    {"message": "The first step is done."},
    {"tool": {"id": "call_2", "title": "Run the tests", "kind": "execute"}},
    {"hold": True},
]

HOLD = [
    {"tool": {"id": "call_1", "title": "Run the tests", "kind": "execute"}},
    {"hold": True},
]

COPY = [{"message": "A line for the copy."}]

# A turn that asks before it runs a command, and a second one that asks about an edit.
ASK = [
    {"message": "I need to run the tests before I change the command."},
    {
        "permission": {
            "id": "call_1",
            "title": "Run the tests",
            "kind": "execute",
        }
    },
    {"message": "The tests pass now."},
]

# Two commands need a yes at once, so the second waits behind the first.
ASKTWO = [
    {"message": "Two commands need a yes."},
    {
        "permissions": [
            {"request": 4201, "id": "call_1", "title": "Run the tests", "kind": "execute"},
            {"request": 4202, "id": "call_2", "title": "Write the notes", "kind": "edit"},
        ]
    },
    {"message": "Both are done."},
]

# A reply that holds a prototype fence: the frame drew while its page stayed blank, so the page
# must paint its own pink where the fence sits.
PROTOTYPE = [
    {
        "message": "```prototype\n"
        "<!doctype html><style>html,body{margin:0;background:#ff0080}</style><p>x</p>\n"
        "```"
    }
]

# Three commands need a yes at once: one card, two rows, one count.
ASKTHREE = [
    {"message": "Three commands need a yes."},
    {
        "permissions": [
            {"request": 4201, "id": "call_1", "title": "Run the tests", "kind": "execute"},
            {"request": 4202, "id": "call_2", "title": "Write the notes", "kind": "edit"},
            {"request": 4203, "id": "call_3", "title": "Read the log", "kind": "read"},
        ]
    },
    {"message": "All three are done."},
]

# A reply with a Rust fence, a TypeScript fence and one prototype fence, for the chat smoke scene.
FENCES = [
    {
        "message": "The same greeting in Rust and TypeScript:\n\n"
        "```rust\n"
        "pub fn greet(name: &str) -> String {\n"
        '    format!("hello {name}")\n'
        "}\n"
        "```\n\n"
        "```ts\n"
        "export function greet(name: string): string {\n"
        "  return `hello ${name}`;\n"
        "}\n"
        "```\n\n"
        "```prototype\n"
        "<!doctype html>\n"
        "<style>html,body{margin:0;display:grid;place-items:center;height:100%;"
        "background:#ff0080;color:#fff;font:16px sans-serif}</style>\n"
        "<p>Prototype frame</p>\n"
        "```"
    }
]

SCRIPTS = {"steps": STEPS, "hold": HOLD, "copy": COPY, "ask": ASK, "asktwo": ASKTWO, "askthree": ASKTHREE, "prototype": PROTOTYPE, "fences": FENCES}

PERMISSION_ID = 4242


def send(message: dict) -> None:
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def update(session: str, kind: str, body: dict) -> dict:
    body["sessionUpdate"] = kind
    return {
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": body},
    }


def chunk(session: str, text: str) -> dict:
    return update(
        session, "agent_message_chunk", {"content": {"type": "text", "text": text}}
    )


def tool_call(session: str, tool: dict) -> dict:
    return update(
        session,
        "tool_call",
        {
            "toolCallId": tool["id"],
            "title": tool["title"],
            "name": tool.get("name", tool["kind"]),
            "kind": tool["kind"],
            "status": "in_progress",
        },
    )


def permission_request(session: str, tool: dict) -> dict:
    """An agent asking the person before it runs a command."""
    return {
        "jsonrpc": "2.0",
        "id": tool.get("request", PERMISSION_ID),
        "method": "session/request_permission",
        "params": {
            "sessionId": session,
            "toolCall": {
                "toolCallId": tool["id"],
                "title": tool["title"],
                "kind": tool["kind"],
                "status": "pending",
            },
            "options": [
                {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "allow-always", "name": "Always allow", "kind": "allow_always"},
                {"optionId": "reject-once", "name": "Deny", "kind": "reject_once"},
            ],
        },
    }


def wait_for(lines, wanted: set[int]) -> None:
    """Read the agent's input until every request in `wanted` is answered."""
    while wanted:
        line = next(lines, None)
        if line is None:
            return
        try:
            reply = json.loads(line)
        except json.JSONDecodeError:
            continue
        if reply.get("id") in wanted:
            wanted.discard(reply["id"])


def tool_update(session: str, change: dict) -> dict:
    return update(
        session, "tool_call_update", {"toolCallId": change["id"], "status": change["status"]}
    )


def play(session: str, script: list[dict], lines) -> bool:
    """Replay the steps; True when the turn stays open."""
    for step in script:
        if "message" in step:
            send(chunk(session, step["message"]))
        elif "tool" in step:
            send(tool_call(session, step["tool"]))
        elif "tool_update" in step:
            send(tool_update(session, step["tool_update"]))
        elif "permission" in step:
            send(permission_request(session, step["permission"]))
            # The person answers in kagan, which replies with this request's own id.
            wanted = {permission_request(session, step["permission"])["id"]}
            wait_for(lines, wanted)
        elif "permissions" in step:
            wanted = set()
            for tool in step["permissions"]:
                send(permission_request(session, tool))
                wanted.add(tool.get("request", PERMISSION_ID))
            # Both answers arrive on this stream, in whichever order the person gives them.
            wait_for(lines, wanted)
        elif "sleep" in step:
            time.sleep(step["sleep"])
        elif "hold" in step:
            return True
    return False


def text_of(blocks: list[dict]) -> str:
    return "".join(block.get("text", "") for block in blocks if block.get("type") == "text")


def histories(state: Path | None) -> Path | None:
    if state is None:
        return None
    histories = state / "sessions"
    histories.mkdir(parents=True, exist_ok=True)
    return histories


def read_history(histories: Path | None, session: str) -> list[dict]:
    if histories is None:
        return []
    try:
        return json.loads((histories / f"{session}.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []


def write_history(histories: Path | None, session: str, messages: list[dict]) -> None:
    if histories is None:
        return
    (histories / f"{session}.json").write_text(json.dumps(messages), encoding="utf-8")


def user_chunk(session: str, message: dict) -> dict:
    chunk: dict = {
        "sessionUpdate": "user_message_chunk",
        "content": {"type": "text", "text": message["text"]},
        "messageId": message["id"],
    }
    return {
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": chunk},
    }


def cursor_update(session: str, message: dict) -> dict:
    number = message["id"].removeprefix("u")
    return {
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session,
            "update": {
                "sessionUpdate": "cursor_update",
                "cursorId": f"c{number}",
                "capabilities": {"fork": {}},
                "anchor": {
                    "type": "user_message",
                    "messageId": message["id"],
                    "position": "before",
                },
            },
        },
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--script", help="a JSON list of steps, replayed for every prompt")
    parser.add_argument("--fork", action="store_true", help="advertise session/fork and keep session histories")
    parser.add_argument("--state", help="where fork histories live (default: $TMPDIR/acp-standin)")
    args, _ = parser.parse_known_args()
    replay = None
    if args.script:
        with open(args.script, encoding="utf-8") as file:
            replay = json.load(file)
    state = Path(args.state) if args.state else Path(os.getenv("TMPDIR", "/tmp")) / "acp-standin"
    histories_dir = histories(state) if args.fork else None
    session = SESSION if not args.fork else f"sess_{uuid.uuid4().hex[:8]}"

    lines = iter(sys.stdin)
    held_request = None
    for line in lines:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        method = message.get("method")
        rid = message.get("id")
        if method == "initialize":
            capabilities: dict = {
                "loadSession": True,
                "promptCapabilities": {"image": False, "embeddedContext": False},
            }
            if args.fork:
                capabilities["sessionCapabilities"] = {"fork": {}}
            send(
                {
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {
                        "protocolVersion": message["params"]["protocolVersion"],
                        "agentCapabilities": capabilities,
                        "authMethods": [],
                        "agentInfo": {"name": "stand-in", "version": "0.0.1"},
                    },
                }
            )
        elif method == "session/new":
            write_history(histories_dir, session, [])
            send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": session}})
        elif method == "session/fork" and histories_dir is not None:
            source = message["params"]["sessionId"]
            if not (histories_dir / f"{source}.json").exists():
                send(
                    {
                        "jsonrpc": "2.0",
                        "id": rid,
                        "error": {"code": -32000, "message": "this conversation is gone"},
                    }
                )
                continue
            cursor = message["params"].get("cursorId")
            past = read_history(histories_dir, source)
            if cursor is not None:
                want = "u" + cursor.removeprefix("c")
                prefix = []
                for entry in past:
                    if entry["id"] == want:
                        break
                    prefix.append(entry)
            else:
                prefix = past
            forked = f"{source}-f{len(list(histories_dir.glob(f'{source}-f*'))) + 1}"
            write_history(histories_dir, forked, prefix)
            send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": forked}})
            session = forked
        elif method == "session/load":
            # The thread's stored id comes back, so a restart resumes the same conversation.
            loaded = message["params"]["sessionId"]
            if histories_dir is not None and not (histories_dir / f"{loaded}.json").exists():
                send(
                    {
                        "jsonrpc": "2.0",
                        "id": rid,
                        "error": {"code": -32000, "message": "this conversation is gone"},
                    }
                )
                continue
            for entry in read_history(histories_dir, loaded):
                send(user_chunk(loaded, entry))
                send(cursor_update(loaded, entry))
            send(
                {
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {"sessionId": loaded},
                }
            )
            session = loaded
        elif method == "session/prompt":
            prompt = text_of(message["params"].get("prompt", []))
            if histories_dir is not None:
                past = read_history(histories_dir, session)
                entry = {"id": f"u{len(past) + 1}", "text": prompt}
                past.append(entry)
                write_history(histories_dir, session, past)
                send(user_chunk(session, entry))
                send(cursor_update(session, entry))
            script = replay
            if script is None:
                word = prompt.strip().split(" ")[0].lower() if prompt.strip() else "copy"
                script = SCRIPTS.get(word, COPY)
            held = play(session, script, lines)
            if not held:
                send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
            else:
                held_request = rid
        elif method == "session/cancel":
            if held_request is not None:
                send(
                    {
                        "jsonrpc": "2.0",
                        "id": held_request,
                        "result": {"stopReason": "cancelled"},
                    }
                )
                held_request = None
        elif method in ("session/set_mode", "session/set_config_option"):
            send({"jsonrpc": "2.0", "id": rid, "result": {}})
        elif rid is not None:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": rid,
                    "error": {"code": -32601, "message": f"no method {method}"},
                }
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
