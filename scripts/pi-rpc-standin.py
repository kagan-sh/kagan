#!/usr/bin/env python3
"""Replay a scripted Pi RPC turn for an isolated kagan, with no real Pi.

`kg thread run --link acp --program "pi ..."` starts this script through a `pi` shim on
PATH, because chat detection reads the command's stem. It answers the commands kagan
sends over `pi --mode rpc` with scripted text, thoughts, tools, notices and one
extension dialog, and records the commands it received in `--state <dir>`.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path

MODELS = [
    {
        "id": "fake",
        "name": "Fake Model",
        "provider": "fake",
        "api": "openai-completions",
        "reasoning": True,
        "input": ["text", "image"],
        "contextWindow": 128000,
        "maxTokens": 8192,
    },
    {
        "id": "other",
        "name": "Other Model",
        "provider": "fake",
        "api": "openai-completions",
        "reasoning": False,
        "input": ["text"],
        "contextWindow": 65536,
        "maxTokens": 4096,
    },
]

LEVELS = ["off", "low", "high"]

DEFAULT = [
    {"thought": "Consider the request. "},
    {"text": "Working on it."},
    {"tool": {"id": "call_1", "name": "read", "args": {"path": "src/lib.rs"}}},
    {"tool_end": {"id": "call_1", "name": "read", "result": "fn main() {}"}},
    {"text": " Done."},
]

TOOLS = [
    {"tool": {"id": "call_1", "name": "read", "args": {"path": "src/lib.rs"}}},
    {"tool_update": {"id": "call_1", "name": "read", "partial": "reading"}},
    {"tool_end": {"id": "call_1", "name": "read", "result": "fn main() {}"}},
    {"text": "Read the file."},
]

HOLD = [
    {"text": "Working..."},
    {"hold": True},
]

DIALOG = [
    {"text": "Before the dialog."},
    {"dialog": {"id": "dialog-1", "method": "confirm", "title": "Run the command?", "message": "It changes files."}},
    {"text": "After."},
]

SCRIPTS = {"default": DEFAULT, "tools": TOOLS, "hold": HOLD, "dialog": DIALOG}


def emit(record: dict) -> None:
    sys.stdout.write(json.dumps(record) + "\n")
    sys.stdout.flush()


def reply(rid, command: str, data=None, success: bool = True) -> None:
    record = {"type": "response", "command": command, "success": success}
    if rid is not None:
        record["id"] = rid
    if success:
        record["data"] = data
    else:
        record["error"] = data
    emit(record)


def arg_value(argv: list[str], flag: str) -> str | None:
    for index, value in enumerate(argv):
        if value == flag and index + 1 < len(argv):
            return argv[index + 1]
        if value.startswith(flag + "="):
            return value.split("=", 1)[1]
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--script", help="a JSON list of steps replayed for every prompt")
    parser.add_argument("--state", help="where received commands are written")
    parser.add_argument("--session", help="the session id to report")
    args, _ = parser.parse_known_args()
    replay = None
    if args.script:
        with open(args.script, encoding="utf-8") as file:
            replay = json.load(file)
    state = Path(args.state) if args.state else Path(os.getenv("TMPDIR", "/tmp")) / "pi-standin"
    state.mkdir(parents=True, exist_ok=True)
    argv = sys.argv[1:]
    requested_model = arg_value(argv, "--model")
    model = MODELS[0]
    level = "off"
    if requested_model:
        pattern, _, suffix = requested_model.partition(":")
        provider, _, ident = pattern.rpartition("/")
        for candidate in MODELS:
            if candidate["provider"] == provider and candidate["id"] == ident:
                model = candidate
                break
        if suffix in LEVELS:
            level = suffix
    if arg_value(argv, "--thinking") in LEVELS:
        level = arg_value(argv, "--thinking")
    session = arg_value(argv, "--session-id") or args.session or "pi-standin-session"
    message_count = 1 if arg_value(argv, "--session-id") else 0
    (state / "args.json").write_text(json.dumps(argv), encoding="utf-8")

    lines = iter(sys.stdin)
    active = False

    def play(steps: list[dict]) -> bool:
        nonlocal active
        held = False
        for step in steps:
            if "thought" in step:
                emit({
                    "type": "message_update",
                    "assistantMessageEvent": {
                        "type": "thinking_delta",
                        "contentIndex": 0,
                        "delta": step["thought"],
                    },
                })
            elif "text" in step:
                emit({
                    "type": "message_update",
                    "assistantMessageEvent": {
                        "type": "text_delta",
                        "contentIndex": 0,
                        "delta": step["text"],
                    },
                })
            elif "tool" in step:
                tool = step["tool"]
                emit({
                    "type": "tool_execution_start",
                    "toolCallId": tool["id"],
                    "toolName": tool["name"],
                    "args": tool.get("args", {}),
                })
            elif "tool_update" in step:
                change = step["tool_update"]
                emit({
                    "type": "tool_execution_update",
                    "toolCallId": change["id"],
                    "toolName": change.get("name", "tool"),
                    "partialResult": {
                        "content": [{"type": "text", "text": change.get("partial", "")}]
                    },
                })
            elif "tool_end" in step:
                change = step["tool_end"]
                emit({
                    "type": "tool_execution_end",
                    "toolCallId": change["id"],
                    "toolName": change.get("name", "tool"),
                    "result": {
                        "content": [{"type": "text", "text": change.get("result", "")}]
                    },
                    "isError": change.get("is_error", False),
                })
            elif "dialog" in step:
                dialog = step["dialog"]
                emit({
                    "type": "extension_ui_request",
                    "id": dialog["id"],
                    "method": dialog["method"],
                    "title": dialog.get("title", ""),
                    "message": dialog.get("message", ""),
                })
                wanted = dialog["id"]
                for line in lines:
                    try:
                        message = json.loads(line)
                    except ValueError:
                        continue
                    if message.get("type") == "extension_ui_response":
                        (state / "dialog-response.json").write_text(line, encoding="utf-8")
                        if message.get("id") == wanted:
                            break
            elif "sleep" in step:
                time.sleep(step["sleep"])
            elif "hold" in step:
                active = True
                return True
        return held

    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except ValueError:
            continue
        kind = message.get("type")
        rid = message.get("id")
        if kind == "get_state":
            reply(
                rid,
                "get_state",
                {
                    "model": model,
                    "thinkingLevel": level,
                    "isStreaming": active,
                    "isCompacting": False,
                    "steeringMode": "one-at-a-time",
                    "followUpMode": "one-at-a-time",
                    "sessionId": session,
                    "autoCompactionEnabled": True,
                    "messageCount": message_count,
                    "pendingMessageCount": 0,
                },
            )
        elif kind == "get_available_models":
            reply(rid, "get_available_models", {"models": MODELS})
        elif kind == "get_available_thinking_levels":
            reply(rid, "get_available_thinking_levels", {"levels": LEVELS})
        elif kind == "get_commands":
            reply(
                rid,
                "get_commands",
                {
                    "commands": [
                        {
                            "name": "review",
                            "description": "Review the current changes",
                            "source": "prompt",
                        },
                        {
                            "name": "skill:kg-cli",
                            "description": "Use the kagan CLI",
                            "source": "skill",
                        },
                    ]
                },
            )
        elif kind == "get_session_stats":
            reply(
                rid,
                "get_session_stats",
                {
                    "contextUsage": {
                        "tokens": 1200,
                        "contextWindow": model["contextWindow"],
                    }
                },
            )
        elif kind == "set_model":
            provider = message.get("provider", "")
            model_id = message.get("modelId", "")
            found = next(
                (
                    candidate
                    for candidate in MODELS
                    if candidate["provider"] == provider and candidate["id"] == model_id
                ),
                None,
            )
            if found:
                model = found
                (state / "set-model.json").write_text(line, encoding="utf-8")
                reply(rid, "set_model", model)
            else:
                reply(rid, "set_model", f"Model not found: {provider}/{model_id}", success=False)
        elif kind == "set_thinking_level":
            requested = message.get("level", "")
            if requested in LEVELS:
                level = requested
                (state / "set-level.json").write_text(line, encoding="utf-8")
                reply(rid, "set_thinking_level", None)
            else:
                reply(rid, "set_thinking_level", f"Unknown thinking level: {requested}", success=False)
        elif kind == "prompt":
            (state / "prompt.json").write_text(line, encoding="utf-8")
            text = str(message.get("message", "")).strip()
            word = text.split(" ")[0].lower() if text else "default"
            script = replay if replay is not None else SCRIPTS.get(word, DEFAULT)
            reply(rid, "prompt", {"disposition": "started"})
            held = play(script)
            if not held:
                emit({
                    "type": "message_end",
                    "message": {"role": "assistant", "content": [], "stopReason": "stop"},
                })
                emit({"type": "agent_settled", "aborted": False})
        elif kind == "abort":
            (state / "abort.json").write_text(line, encoding="utf-8")
            reply(rid, "abort", None)
            if active:
                active = False
                emit({"type": "agent_settled", "aborted": True})
        elif kind == "extension_ui_response":
            (state / "dialog-response.json").write_text(line, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
