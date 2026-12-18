#!/usr/bin/env python3
"""Drive an isolated offscreen kagan with keys only and fail when a task needs a pointer.

The tasks are the keyboard-only part of the persona study in `.plans/keys`: a shuffled
list of the things a person does in kagan. The harness starts its own app on a temp data
folder, seeds shell programs only (never an agent), and sends `kg ui key` and
`kg ui type`, never `kg ui click`. Every Tab must leave a focused control; a task whose
control no key reaches fails with the pointer it would have needed.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ANSI = re.compile(r"\x1b(\[[0-9;?]*[A-Za-z]|.)")
# shortcut: the chords below are today's keymap; a lane that moves one (2, 3 or 4)
# updates this harness in the same commit, because `kg keymap get` lists overrides only.
TASKS = [
    "needs-you",
    "tab-cycle",
    "new-thread",
    "threads",
    "search",
    "command-list",
    "settings",
    "changes-review",
    "terminal",
    "sidebars",
    "drawer",
    # Its toast stays over the footer after the restore, so it runs after every shot.
    "archive-restore",
]
PROBES = {
    "terminal-tabs": "probe_terminal_tabs",
}
NOT_RUN = {
    "chat": "needs an ACP agent, and a real agent is never started in this harness",
    "plugin": "the header command is not seeded; its key is managed in Settings → Keyboard",
}


AGENTS = ("opencode", "claude", "codex", "agy", "grok", "kimi", "amp", "copilot", "pi", "goose", "aider")


class TaskFailed(Exception):
    pass


class GapOpen(TaskFailed):
    """The documented gap is still there, so the probe has no task to promote yet."""


class Kagan:
    def __init__(self, binary: Path, root: Path) -> None:
        self.binary = binary
        self.root = root
        self.data = root / "data"
        self.socket = root / "app.sock"
        self.log = root / "app.log"
        self.env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("KG_", "KAGAN_"))
        }
        self.env.update(
            KG_DATA_DIR=str(self.data),
            KG_SOCKET=str(self.socket),
            KG_NO_START="1",
            HOME=str(root / "home"),
        )
        # The app also finds programs through `$SHELL -l`, so the login shell and PATH lead only to
        # stand-ins: a real agent program refuses, and the person's accounts stay out of reach.
        blocked = root / "blocked"
        blocked.mkdir(parents=True, exist_ok=True)
        for name in AGENTS:
            stub = blocked / name
            stub.write_text(f"#!/bin/sh\necho 'keyboard.py: {name} is a real agent program' >&2\nexit 127\n")
            stub.chmod(0o755)
        login = root / "login-shell"
        login.write_text('#!/bin/sh\n[ "$1" = -l ] && shift\nexec /bin/sh "$@"\n')
        login.chmod(0o755)
        self.env.update(PATH=f"{blocked}:{self.env.get('PATH', '')}", SHELL=str(login))
        self.app: subprocess.Popen[bytes] | None = None
        # Clients that wait for the person, such as `kg thread ask`, so a seed can start one and
        # a task can answer it without holding the run.
        self.waiting: list[subprocess.Popen[bytes]] = []

    def run(self, *args: str, check: bool = True) -> str:
        result = subprocess.run(
            [str(self.binary), *args],
            env=self.env,
            capture_output=True,
            text=True,
        )
        if check and result.returncode != 0:
            raise TaskFailed(f"kg {' '.join(args)}: {result.stderr.strip() or result.stdout.strip()}")
        return result.stdout

    def spawn(self, *args: str) -> None:
        self.waiting.append(
            subprocess.Popen(
                [str(self.binary), *args],
                env=self.env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        )

    def start(self) -> None:
        self.data.mkdir(parents=True, exist_ok=True)
        (self.root / "home").mkdir(exist_ok=True)
        log = self.log.open("wb")
        self.app = subprocess.Popen(
            [str(self.binary), "--offscreen"],
            env=self.env,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        log.close()
        deadline = time.monotonic() + 30
        while not self.socket.exists():
            if time.monotonic() > deadline:
                raise SystemExit(f"keyboard: the app did not listen; see {self.log}")
            if self.app.poll() is not None:
                raise SystemExit(f"keyboard: the app exited; see {self.log}")
            time.sleep(0.1)
        self.run("open")
        self.wait(lambda snap: snap.one("sidebar-new-thread") is not None, "the window")

    def stop(self) -> None:
        for process in self.waiting:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
        self.waiting.clear()
        if self.app is None:
            return
        self.run("window quit", check=False)
        try:
            self.app.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(self.app.pid, signal.SIGKILL)
            self.app.wait()
        self.app = None
        self.socket.unlink(missing_ok=True)

    def snapshot(self) -> "Snapshot":
        return Snapshot(json.loads(self.run("ui", "snapshot", "--json"))["ui"]["elements"])

    def wait(self, predicate, what: str, timeout: float = 8.0) -> "Snapshot":
        deadline = time.monotonic() + timeout
        while True:
            snap = self.snapshot()
            if predicate(snap):
                return snap
            if time.monotonic() > deadline:
                focused = ", ".join(snap.focused_ids()) or "-"
                raise TaskFailed(f"waited for {what}; focused {focused}")
            time.sleep(0.1)

    def key(self, chord: str, *, tab: bool = False) -> None:
        self.run("ui", "key", chord)
        if tab:
            snap = self.snapshot()
            if not snap.focused():
                raise TaskFailed(f"Tab ended with focused=- (after {chord})")

    def type(self, text: str) -> None:
        self.run("ui", "type", text)


class Snapshot:
    def __init__(self, elements: list[dict]) -> None:
        self.elements = elements

    def one(self, element_id: str) -> dict | None:
        for element in self.elements:
            if element["id"] == f'Name("{element_id}")':
                return element
        return None

    def focused(self) -> list[dict]:
        return [element for element in self.elements if element.get("focused") is True]

    def focused_ids(self) -> list[str]:
        return [element["id"] for element in self.focused()]

    def labels(self, role: str) -> list[str]:
        return [
            element["label"]
            for element in self.elements
            if element.get("role") == role and element.get("label")
        ]

    def selected_thread(self) -> str | None:
        for element in self.elements:
            if element.get("role") == "TreeItem" and element.get("selected") is True:
                return element.get("label")
        return None

    def value(self, element_id: str) -> str | None:
        element = self.one(element_id)
        return None if element is None else element.get("value")

    def visible(self, element_id: str) -> bool:
        element = self.one(element_id)
        return element is not None and element.get("visible") is True

    def found(self) -> list[str]:
        return [
            element["label"]
            for element in self.elements
            if element["id"].startswith('Name("found-') and element.get("label")
        ]

    def shows_thread(self, thread: str) -> bool:
        element = self.one(f"thread-{thread}")
        return element is not None and element.get("visible") is True


def git(path: Path, *args: str) -> None:
    subprocess.run(
        ["git", "-C", str(path), "-c", "user.name=Keyboard", "-c", "user.email=keyboard@example.com", *args],
        check=True,
        capture_output=True,
    )


def seed(app: Kagan) -> dict[str, str]:
    projects: dict[str, str] = {}
    for name in ("orbit-api", "orbit-web", "infra"):
        folder = app.root / "projects" / name
        folder.mkdir(parents=True)
        (folder / "src").mkdir()
        (folder / "README.md").write_text(f"{name}\n")
        (folder / "src" / "main.rs").write_text("fn main() {}\n")
        git(folder, "init", "-q")
        git(folder, "add", "-A")
        git(folder, "commit", "-qm", "initial")
        added = json.loads(app.run("project", "add", str(folder), "--json"))["project"]
        projects[name] = added["id"]

    app.run("program", "save", "Harness sleep", "sleep 100000")
    for project in projects.values():
        app.run("project", "set-program", project, "sleep 100000")

    def thread(project: str, program: str, environment: str, title: str) -> str:
        result = json.loads(
            app.run(
                "thread",
                "run",
                "--project-id",
                project,
                "--program",
                program,
                "--environment",
                environment,
                "--title",
                title,
                "--json",
            )
        )
        return result["thread"]["id"]

    ids = {
        "ask": thread(projects["orbit-api"], "sleep 100000", "project-default", "Fix token refresh race"),
        "term": thread(projects["orbit-api"], "/bin/sh", "project-default", "Add request tracing"),
        "review": thread(projects["orbit-api"], "/bin/sh", "worktree", "Review PR: retry policy"),
        "web": thread(projects["orbit-web"], "sleep 100000", "project-default", "Table virtualization bug"),
        "old": thread(projects["infra"], "sleep 100000", "project-default", "Terraform 1.11 upgrade"),
    }
    ids.update(projects)
    app.run("thread", "terminal", "new", ids["term"])

    details = json.loads(app.run("thread", "details", ids["review"], "--json"))["details"]
    folder = Path(details["folder"])
    (folder / "src" / "retry.rs").write_text(
        "pub fn attempts(base: u32) -> u32 {\n    base * 2\n}\n"
    )
    with (folder / "src" / "main.rs").open("a") as main:
        main.write("\n// retry policy\n")

    # The ask waits for its answer, so it runs beside the seed; the needs-you task answers it
    # through the card with keys only.
    app.spawn(
        "thread",
        "ask",
        ids["ask"],
        "Refresh a token that is already rotating?",
        "--option",
        "reuse=Reuse the rotation",
        "--option",
        "new=Issue a new one",
    )
    return ids


class Harness:
    def __init__(self, app: Kagan, ids: dict[str, str], shots: Path | None) -> None:
        self.app = app
        self.ids = ids
        self.shots = shots

    def shot(self, name: str) -> None:
        if self.shots is None:
            return
        self.shots.mkdir(parents=True, exist_ok=True)
        self.app.run("ui", "screenshot", str(self.shots / f"keys7-{name}.png"))

    def select(self, label: str) -> None:
        if self.app.snapshot().selected_thread() == label:
            return
        self.app.key("cmd-shift-f")
        self.app.wait(lambda snap: snap.one("command-list") is not None, "the thread search")
        self.app.type(label)
        self.app.wait(lambda snap: label in snap.found(), f"a result for {label!r}")
        self.app.key("enter")
        self.app.wait(lambda snap: snap.selected_thread() == label, f"thread {label!r}")

    def thread_rows(self) -> list[str]:
        return [
            element["label"]
            for element in self.app.snapshot().elements
            if element.get("role") == "TreeItem"
            and element["id"].startswith('Name("thread-')
            and element.get("label")
        ]

    def tab_to(self, predicate, what: str, limit: int = 40) -> dict:
        for _ in range(limit):
            self.app.key("tab", tab=True)
            snap = self.app.snapshot()
            for element in snap.focused():
                if predicate(element):
                    return element
        raise TaskFailed(f"Tab never reached {what}")

    def focus(self, element_id: str, what: str | None = None) -> None:
        self.app.wait(
            lambda snap: any(
                element["id"] == f'Name("{element_id}")' for element in snap.focused()
            ),
            what or f"{element_id} focused",
        )

    def ask_drawn(self, snap: Snapshot) -> bool:
        return any(
            element["id"].startswith('Name("ask-card-') for element in snap.elements
        )

    def ask_picked(self, snap: Snapshot) -> bool:
        return any(
            element["id"].startswith('Name("ask-option-') and element.get("selected") is True
            for element in snap.elements
        )

    def needs_you(self) -> None:
        # The ask is spawned beside the seed and takes a moment to raise its question.
        self.app.wait(
            lambda snap: snap.value(f"thread-{self.ids['ask']}") == "needs you",
            "the needs-you mark",
        )
        self.app.key("cmd-shift-j")
        self.app.wait(
            lambda snap: snap.selected_thread() == "Fix token refresh race", "the needs-you thread"
        )
        self.app.wait(self.ask_drawn, "the question's card")
        # The question is the ask card in Questions: the section key reaches the panel's tab,
        # and the card follows it in the Tab order.
        self.app.key("f6")
        self.tab_to(
            lambda element: element["id"].startswith(
                ('Name("ask-card-', 'Name("ask-header-row-')
            ),
            "the question's card",
        )
        # A digit picks its row without a pointer. The question stays open: kg ui may not answer
        # a person-only question, so the harness proves the pick and the shot, not the submit.
        self.app.key("1")
        self.app.wait(self.ask_picked, "the picked option")
        self.shot("needs-you")
        if not self.app.snapshot().focused():
            raise TaskFailed("picking an option left focused=-")

    def tab_cycle(self) -> None:
        self.app.key("cmd-shift-l")
        snap = self.app.snapshot()
        if not snap.focused():
            raise TaskFailed("the sidebar row did not take the keyboard")
        for _ in range(40):
            self.app.key("tab", tab=True)
        for _ in range(10):
            self.app.key("shift-tab", tab=True)

    def new_thread(self) -> None:
        # The app opens on the form when it has no thread yet; close it before Cmd+N.
        for _ in range(3):
            if self.app.snapshot().one("start-title") is None:
                break
            self.app.key("escape")
        # A previous task may have left the keyboard on a project row, where Cmd+N opens that
        # project's form; show the seeded thread so the answer does not depend on the walk.
        self.tab_to(
            lambda element: element["id"] == f'Name("thread-{self.ids["ask"]}")',
            "the seeded thread's row",
        )
        self.app.key("cmd-n")
        self.focus("start-title")
        snap = self.app.snapshot()
        selected = [
            element["id"]
            for element in snap.elements
            if element.get("selected") is True and element["id"].startswith('Name("program-')
        ]
        if not any("Harness sleep" in element for element in selected):
            raise TaskFailed(
                "the form would start a real agent; refusing to press Enter "
                f"(selected {selected or 'nothing'})"
            )
        self.app.type("Harness thread")
        self.app.wait(
            lambda snap: snap.value("start-title") == "Harness thread", "the title's value"
        )
        for _ in range(3):
            self.app.key("enter")
            try:
                self.app.wait(
                    lambda snap: snap.selected_thread() == "Harness thread",
                    "the new thread",
                    timeout=2.0,
                )
                break
            except TaskFailed:
                continue
        else:
            raise TaskFailed("Enter in the Title did not start the thread")
        self.focus("terminal")
        if self.app.snapshot().one("chat-prompt") is not None:
            raise TaskFailed("the new thread opened the chat surface; a real agent started")

    def threads(self) -> None:
        self.select("Table virtualization bug")
        self.app.key("ctrl-shift-tab")
        before = self.app.snapshot().selected_thread()
        self.app.key("ctrl-tab")
        self.app.wait(
            lambda snap: snap.selected_thread() not in (None, before), "the next thread"
        )
        self.app.key("ctrl-shift-tab")
        self.app.wait(lambda snap: snap.selected_thread() == before, "the previous thread")
        rows = self.thread_rows()
        if len(rows) < 3:
            raise TaskFailed(f"the list shows {len(rows)} threads; no third row to jump to")
        self.app.key("cmd-1")
        self.app.wait(lambda snap: snap.selected_thread() == rows[0], f"thread 1 {rows[0]!r}")
        self.app.key("cmd-3")
        self.app.wait(lambda snap: snap.selected_thread() == rows[2], f"thread 3 {rows[2]!r}")

    def search(self) -> None:
        self.select("Table virtualization bug")
        self.app.key("cmd-shift-f")
        self.app.wait(lambda snap: snap.one("command-list") is not None, "the thread search")
        self.app.type("Terraform")
        self.app.wait(
            lambda snap: "Terraform 1.11 upgrade" in snap.found(),
            "a result for 'Terraform'",
        )
        self.app.key("enter")
        self.app.wait(
            lambda snap: snap.selected_thread() == "Terraform 1.11 upgrade",
            "the searched thread",
        )
        # Arrows move through the results, and Enter opens the one under the cursor.
        self.app.key("cmd-shift-f")
        self.app.wait(lambda snap: snap.one("command-list") is not None, "the thread search")
        self.app.type("vi")
        found = self.app.wait(lambda snap: len(snap.found()) >= 2, "two search results").found()
        self.app.key("down")
        self.app.key("enter")
        self.app.wait(
            lambda snap: snap.selected_thread() == found[1], f"the second result {found[1]!r}"
        )

    def settings(self) -> None:
        self.app.key("cmd-,")
        self.focus("settings-sections")
        self.app.key("down")
        self.app.key("down")
        self.app.key("enter")
        self.app.wait(
            lambda snap: snap.one("settings-section-keyboard") is not None
            and snap.one("settings-section-keyboard").get("selected") is True,
            "the Keyboard section",
        )
        self.shot("settings")
        self.app.key("escape")
        self.app.wait(lambda snap: snap.one("settings-sections") is None, "Settings to close")
        if not self.app.snapshot().focused():
            raise TaskFailed("closing Settings left focused=-")

    def archive_restore(self) -> None:
        self.select("Add request tracing")
        self.app.key("cmd-shift-backspace")
        self.app.wait(
            lambda snap: "Add request tracing" not in snap.labels("TreeItem"),
            "the thread to leave the list",
        )
        self.app.key("cmd-shift-l")
        self.tab_to(lambda element: element["id"] == 'Name("archived")', "the Archived button")
        self.app.key("enter")
        self.focus("archived-search")
        self.app.type("Add request tracing")
        row = self.tab_to(
            lambda element: element.get("label") == "Add request tracing", "the archived row"
        )
        if row.get("role") != "TreeItem":
            raise TaskFailed("the archived row is not a row")
        self.app.key("enter")
        self.focus("terminal")
        self.app.key("cmd-shift-r")
        self.app.wait(
            lambda snap: "Add request tracing" in snap.labels("TreeItem"),
            "the restored thread",
        )

    def right_tab(self, element_id: str) -> None:
        # The terminal's F6 lands on the page header first, so walk until the drawer holds focus.
        for _ in range(5):
            self.app.key("f6")
            focused = self.app.snapshot().focused()
            if any(
                "right-sidebar" in entry
                for element in focused
                for entry in element.get("path", [])
            ):
                break
        else:
            raise TaskFailed("F6 never reached the right panel")
        # The row draws whole tabs and keeps the waiting Questions tab and the chosen one, so a
        # tab with more company can sit in the `+N` gate; the gate is a Tab stop of its own.
        for _ in range(8):
            snap = self.app.snapshot()
            if any(element["id"] == f'Name("{element_id}")' for element in snap.focused()):
                self.app.key("enter")
                self.app.wait(
                    lambda snap: snap.one(element_id) is not None
                    and snap.one(element_id).get("selected") is True,
                    f"{element_id} selected",
                )
                return
            if any(element["id"] == 'Name("right-tab-more")' for element in snap.focused()):
                self.right_tab_from_gate(element_id)
                return
            self.app.key("tab", tab=True)
        raise TaskFailed(f"the right panel never reached {element_id}")

    def right_tab_from_gate(self, element_id: str) -> None:
        tab = element_id.removesuffix("-header")
        row = f'Name("right-tab-all-{tab}")'
        self.app.key("enter")
        self.app.wait(
            lambda snap: snap.one("right-tab-all-menu") is not None, "the tab gate"
        )
        snap = self.app.snapshot()
        rows = [
            element["id"]
            for element in snap.elements
            if element["id"].startswith('Name("right-tab-all-')
            and element.get("role") == "MenuItem"
        ]
        if row not in rows:
            raise TaskFailed(f"the tab gate does not list {tab}: {rows}")
        # A fresh menu selects nothing, and the first Down takes the first row, so reaching the
        # row takes its place plus one.
        for _ in range(rows.index(row) + 1):
            self.app.key("down")
        self.app.key("enter")
        self.app.wait(
            lambda snap: snap.one(element_id) is not None
            and snap.one(element_id).get("selected") is True,
            f"{element_id} selected from the tab gate",
        )

    def changes_review(self) -> None:
        self.select("Review PR: retry policy")
        self.right_tab("changes-header")
        self.app.wait(
            lambda snap: any(
                element["id"].startswith('Name("change-') for element in snap.elements
            ),
            "the changed files",
        )
        self.tab_to(lambda element: element["id"].startswith('Name("change-'), "a changed file")
        self.app.key("enter")
        self.focus("review-keys")
        self.app.key("down")
        # A slow frame can eat the key that opens the comment box; pressing it again is safe,
        # because it does nothing once the box holds the keyboard.
        deadline = time.monotonic() + 8
        while True:
            self.app.key("c")
            if any(
                element["id"] == 'Name("review-comment-input")'
                for element in self.app.snapshot().focused()
            ):
                break
            if time.monotonic() > deadline:
                raise TaskFailed("c never opened the review's comment box")
        self.app.type("Keyboard harness comment")
        self.app.key("enter")
        self.focus("review-keys")
        snap = self.app.snapshot()
        send = snap.one("review-send")
        if send is None or "(1)" not in (send.get("label") or ""):
            raise TaskFailed("adding a comment did not put it in Send review")
        self.shot("review")
        self.app.key("cmd-enter")
        self.app.wait(lambda snap: snap.one("review-keys") is None, "the review to close")
        if not self.app.snapshot().focused():
            raise TaskFailed("sending the review left focused=-")

    def terminal(self) -> None:
        # A terminal owns Tab, so its own key is the door the section walk cannot swallow.
        self.app.key("ctrl-`")
        self.focus("terminal")
        self.app.type("echo keyboard-ok")
        self.app.key("enter")
        deadline = time.monotonic() + 8
        while True:
            screen = json.loads(self.app.run("thread", "screen", self.ids["review"]))["screen"]
            if "keyboard-ok" in ANSI.sub("", screen):
                return
            if time.monotonic() > deadline:
                raise TaskFailed("the terminal did not receive the typed command")
            time.sleep(0.2)

    def sidebars(self) -> None:
        for chord, element_id in (
            ("cmd-b", "left-sidebar-toggle"),
            ("cmd-alt-b", "right-sidebar-toggle"),
        ):
            before = self.app.snapshot().value(element_id)
            self.app.key(chord)
            self.app.wait(
                lambda snap: snap.value(element_id) is not None
                and snap.value(element_id) != before,
                f"{element_id} to toggle",
            )
            if not self.app.snapshot().focused():
                raise TaskFailed(f"toggling {element_id} left focused=-")
            self.app.key(chord)
            self.app.wait(
                lambda snap: snap.value(element_id) == before,
                f"{element_id} to return",
            )
        self.app.key("cmd-shift-y")
        self.app.wait(
            lambda snap: snap.one("activity-log") is not None, "the activity log"
        )
        self.app.key("cmd-shift-y")
        self.app.wait(
            lambda snap: snap.one("activity-log") is None,
            "the activity log to close",
        )

    def drawer(self) -> None:
        state = self.app.snapshot().value("right-sidebar-toggle") or ""
        if state.startswith("shown"):
            self.app.key("cmd-alt-b")
            self.app.wait(
                lambda snap: snap.one("right-sidebar") is None,
                "the drawer to close before it is opened",
            )
        self.app.key("cmd-alt-b")
        self.app.wait(lambda snap: snap.one("right-sidebar") is not None, "the drawer")
        for _ in range(4):
            self.app.key("f6")
            focused = self.app.snapshot().focused()
            if any(
                "right-sidebar" in entry
                for element in focused
                for entry in element.get("path", [])
            ):
                break
        else:
            raise TaskFailed("F6 never reached the drawer")
        self.app.key("escape")
        self.app.wait(lambda snap: snap.one("right-sidebar") is None, "the drawer to close")

    def command_list(self) -> None:
        # The layer's own field takes the keyboard and reports it; Tab keeps it in the ring, and
        # typing filters the rows and Enter runs the one on screen.
        self.app.key("cmd-shift-p")
        self.app.wait(lambda snap: snap.one("command-list") is not None, "the command list")
        self.focus("command-search", "the command list's search field")
        self.app.key("tab", tab=True)
        self.focus("command-search", "the search field after Tab")
        self.app.type("shortcut sheet")
        self.app.wait(
            lambda snap: snap.one("command-ShortcutSheet") is not None, "the filtered row"
        )
        self.app.key("enter")
        self.app.wait(lambda snap: snap.one("shortcut-sheet") is not None, "the sheet it ran")
        self.app.key("escape")
        self.app.wait(lambda snap: snap.one("shortcut-sheet") is None, "the sheet to close")

    def probe_terminal_tabs(self) -> None:
        self.select("Add request tracing")
        self.app.key("cmd-t")
        self.app.wait(
            lambda snap: snap.one("right-tab-terminal-2") is not None, "a second terminal tab"
        )
        for _ in range(6):
            self.app.key("f6")
            if any(
                element["id"] == 'Name("right-tab-terminal-2")'
                for element in self.app.snapshot().focused()
            ):
                raise TaskFailed("F6 reaches the selected terminal tab now; write its task")
        raise GapOpen("F6 never puts the selected extra terminal tab first")


def run(app: Kagan, tasks: list[str], shots: Path | None) -> int:
    ids = seed(app)
    harness = Harness(app, ids, shots)
    harness.shot("start")
    failures = 0
    for name in tasks:
        started = time.monotonic()
        try:
            getattr(harness, name.replace("-", "_"))()
        except GapOpen as reason:
            print(f"keyboard: not in the gate: {name}: {reason}", file=sys.stderr)
        except TaskFailed as error:
            failures += 1
            print(f"keyboard: FAIL {name}: {error}", file=sys.stderr)
        else:
            print(f"keyboard: ok {name} ({time.monotonic() - started:.1f}s)")
    for name, probe in PROBES.items():
        try:
            getattr(harness, probe)()
        except GapOpen as reason:
            print(f"keyboard: not in the gate: {name}: {reason}", file=sys.stderr)
        except TaskFailed as error:
            failures += 1
            print(f"keyboard: FAIL {name}: {error}", file=sys.stderr)
    for name, reason in NOT_RUN.items():
        print(f"keyboard: not run: {name}: {reason}", file=sys.stderr)
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="target/debug/kg")
    parser.add_argument("--keep", action="store_true", help="keep the temp folder and the app")
    parser.add_argument(
        "--shots",
        type=Path,
        help="write keys7-*.png screenshots into this folder",
    )
    parser.add_argument(
        "--tasks",
        default=",".join(TASKS),
        help=f"comma-separated tasks ({', '.join(TASKS)})",
    )
    args = parser.parse_args()

    if sys.platform != "darwin":
        print(f"keyboard: skipped on {sys.platform}; offscreen capture is proven on macOS only")
        return 0
    binary = Path(args.binary).resolve()
    if not binary.is_file():
        print(f"keyboard: {binary} is missing", file=sys.stderr)
        return 1
    tasks = [name for name in args.tasks.split(",") if name]
    unknown = [name for name in tasks if name not in TASKS]
    if unknown:
        print(f"keyboard: unknown tasks: {', '.join(unknown)}", file=sys.stderr)
        return 1

    root = Path(tempfile.mkdtemp(prefix="kagan-keyboard-"))
    print(f"keyboard: {root}")
    app = Kagan(binary, root)
    kept = args.keep
    try:
        app.start()
        failures = run(app, tasks, args.shots)
        if failures:
            kept = True
            print(f"keyboard: {failures} task(s) need a key that is not there", file=sys.stderr)
            print(f"keyboard: log {app.log}", file=sys.stderr)
            return 1
        print("keyboard: ok")
        return 0
    except BaseException:
        kept = True
        raise
    finally:
        app.stop()
        if kept:
            print(f"keyboard: kept {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
