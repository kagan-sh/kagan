#!/usr/bin/env python3
"""Replay a scripted ACP turn for an isolated kagan, with no real agent.

`kg thread run --link acp --program` starts this file, and the first word of each
prompt picks the script it replays. A script is a list of steps sent as
`session/update` notifications: a text chunk, a tool call, its end, and a pause.
`--script <file>` replays one JSON list of the same steps for every prompt.
A script that ends without `hold` ends the turn; `hold` leaves it open, as an
agent still working would.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time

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

SCRIPTS = {"steps": STEPS, "hold": HOLD, "copy": COPY, "ask": ASK, "asktwo": ASKTWO, "askthree": ASKTHREE, "prototype": PROTOTYPE}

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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--script", help="a JSON list of steps, replayed for every prompt")
    args, _ = parser.parse_known_args()
    replay = None
    if args.script:
        with open(args.script, encoding="utf-8") as file:
            replay = json.load(file)

    lines = iter(sys.stdin)
    for line in lines:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        method = message.get("method")
        rid = message.get("id")
        if method == "initialize":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {
                        "protocolVersion": message["params"]["protocolVersion"],
                        "agentCapabilities": {
                            "loadSession": True,
                            "promptCapabilities": {"image": False, "embeddedContext": False},
                        },
                        "authMethods": [],
                        "agentInfo": {"name": "stand-in", "version": "0.0.1"},
                    },
                }
            )
        elif method == "session/new":
            send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": SESSION}})
        elif method == "session/load":
            # The thread's stored id comes back, so a restart resumes the same conversation.
            send(
                {
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {"sessionId": message["params"]["sessionId"]},
                }
            )
        elif method == "session/prompt":
            prompt = text_of(message["params"].get("prompt", []))
            script = replay
            if script is None:
                word = prompt.strip().split(" ")[0].lower() if prompt.strip() else "copy"
                script = SCRIPTS.get(word, COPY)
            held = play(SESSION, script, lines)
            if not held:
                send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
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
