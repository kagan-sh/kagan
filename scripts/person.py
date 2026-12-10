#!/usr/bin/env python3
"""Drive one isolated offscreen kagan the way the person did, and fail on the bugs they found.

Each scenario makes the person's data with `kg` commands, drives the window with `kg ui`,
and asserts on `kg ui snapshot`, which is what is drawn. `sound` runs after every step and
checks three named pairs only: the person's words stay inside their message bubble, the
threads scroll bar never covers a row's action button, and a chat shows at most one working
mark. A scenario whose fix is not on main yet is marked `expect_fail` with its branch.
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from keyboard import Kagan, Snapshot, TaskFailed, git

CONTAIN = ("chat-message-words-", "chat-message-bubble-")
APART = ("threads-scroll-strip", "thread-actions-")
LIVE = ("chat-working", "chat-turn-")
# A list item is the block v0.18.0 sized to its own longest line, so 400 characters runs past.
LONG_LINE = "- " + "x" * 400
CHILD_PROGRAM = "sleep 100000"
# `kg ui key` spells a modifier as the host's keyboard does, and `cmd` is the platform key, which
# no Linux shortcut uses: the secondary modifier is `ctrl` there.
SECONDARY = "cmd" if sys.platform == "darwin" else "ctrl"


class Skipped(Exception):
    """The gesture or the element the scenario needs does not exist in this build."""


class Unproven(Exception):
    """The element the assertion needs is not drawn into `kg ui snapshot`, so it proves nothing."""


def name_of(element: dict) -> str:
    raw = element["id"]
    return raw[6:-2] if raw.startswith('Name("') and raw.endswith('")') else raw


def ok(condition: bool, message: str) -> None:
    if not condition:
        raise TaskFailed(message)


def span_seconds(text: str) -> int:
    words = text.split()
    seconds = 0
    for index, word in enumerate(words):
        if word in ("s", "sec") and index:
            seconds += int(words[index - 1])
        if word in ("min", "mins", "m") and index:
            seconds += 60 * int(words[index - 1])
    return seconds


class Screen(Snapshot):
    def prefixed(self, prefix: str) -> list[dict]:
        return [
            element
            for element in self.elements
            if name_of(element).startswith(prefix) and element.get("visible") is True
        ]

    def bounds(self, element: dict) -> dict:
        return element["bounds"]

    def suffix(self, element: dict) -> str:
        return name_of(element)[len(CONTAIN[0]) :]

    def inside(self, child: dict, parent: dict, slack: float = 0.5) -> bool:
        inner = self.bounds(child)
        outer = self.bounds(parent)
        return (
            inner["x"] >= outer["x"] - slack
            and inner["y"] >= outer["y"] - slack
            and inner["x"] + inner["width"] <= outer["x"] + outer["width"] + slack
            and inner["y"] + inner["height"] <= outer["y"] + outer["height"] + slack
        )

    def overlaps(self, first: dict, second: dict) -> bool:
        a = self.bounds(first)
        b = self.bounds(second)
        return (
            a["x"] < b["x"] + b["width"]
            and b["x"] < a["x"] + a["width"]
            and a["y"] < b["y"] + b["height"]
            and b["y"] < a["y"] + a["height"]
        )

    def working_marks(self) -> list[dict]:
        marks = self.prefixed(LIVE[0])
        marks += [
            element
            for element in self.prefixed(LIVE[1])
            if (element.get("value") or "").split(" · ")[-1] == "busy"
        ]
        return marks

    def message_with(self, text: str) -> dict | None:
        for element in self.elements:
            if name_of(element).startswith("chat-message-") and text in (
                element.get("value") or ""
            ):
                return element
        return None


def sound(snapshot: Screen) -> None:
    for words in snapshot.prefixed(CONTAIN[0]):
        bubble = snapshot.one(CONTAIN[1] + snapshot.suffix(words))
        if bubble is None or bubble.get("visible") is not True:
            continue
        ok(
            snapshot.inside(words, bubble),
            f"the words {name_of(words)} leave their bubble {name_of(bubble)}",
        )
    for bar in snapshot.prefixed(APART[0]):
        for button in snapshot.prefixed(APART[1]):
            ok(
                not snapshot.overlaps(bar, button),
                f"the scroll bar {name_of(bar)} covers the row action {name_of(button)}",
            )
    marks = snapshot.working_marks()
    ok(
        len(marks) <= 1,
        "two working marks in one chat: " + ", ".join(name_of(mark) for mark in marks),
    )


class Person(Kagan):
    def __init__(self, binary: Path, root: Path) -> None:
        super().__init__(binary, root)
        shim = root / "bin"
        shim.mkdir(exist_ok=True)
        program = shim / "opencode"
        program.write_text(
            f'#!/bin/sh\nexec {sys.executable} {Path(__file__).resolve().parent / "acp-standin.py"} "$@"\n'
        )
        program.chmod(0o755)
        self.env["PATH"] = f"{shim}:{self.env.get('PATH', '')}"

    def snapshot(self) -> Screen:
        return Screen(json.loads(self.run("ui", "snapshot", "--json"))["ui"]["elements"])

    @staticmethod
    def shape(snapshot: Screen) -> list[tuple]:
        return [
            (
                element["id"],
                element.get("bounds"),
                element.get("visible"),
                element.get("focused"),
                element.get("selected"),
            )
            for element in snapshot.elements
        ]

    def settled(self, timeout: float = 8.0) -> Screen:
        deadline = time.monotonic() + timeout
        previous = None
        while True:
            snapshot = self.snapshot()
            shape = self.shape(snapshot)
            if shape == previous:
                return snapshot
            previous = shape
            if time.monotonic() > deadline:
                return snapshot
            time.sleep(0.05)

    def acted(self) -> Screen:
        snapshot = self.settled()
        sound(snapshot)
        return snapshot

    def until(self, predicate, what: str, timeout: float = 8.0) -> Screen:
        deadline = time.monotonic() + timeout
        while True:
            snapshot = self.settled()
            if predicate(snapshot):
                sound(snapshot)
                return snapshot
            if time.monotonic() > deadline:
                focused = ", ".join(snapshot.focused_ids()) or "-"
                raise TaskFailed(f"waited for {what}; focused {focused}")
            time.sleep(0.1)

    def poll(self, predicate, timeout: float = 5.0) -> Screen:
        deadline = time.monotonic() + timeout
        while True:
            snapshot = self.settled()
            if predicate(snapshot) or time.monotonic() > deadline:
                sound(snapshot)
                return snapshot
            time.sleep(0.1)

    def watch(self, predicate, timeout: float = 8.0) -> Screen:
        deadline = time.monotonic() + timeout
        while True:
            snapshot = self.settled()
            if predicate(snapshot) or time.monotonic() > deadline:
                return snapshot
            time.sleep(0.1)

    def click(self, element_id: str, within: str | None = None) -> Screen:
        command = ["ui", "click", element_id]
        if within:
            command += ["--within", within]
        self.run(*command)
        return self.acted()

    def drag(self, source: str, target: str) -> Screen:
        self.run("ui", "drag", source, target)
        return self.acted()

    def key(self, chord: str) -> Screen:
        self.run("ui", "key", chord)
        return self.acted()

    def type(self, text: str) -> Screen:
        self.run("ui", "type", text)
        return self.acted()

    def restart(self) -> Screen:
        self.stop()
        self.start()
        return self.settled()

    def shot(self, path: Path) -> None:
        self.settled()
        self.run("ui", "screenshot", str(path))

    def clear_overlays(self) -> None:
        for _ in range(3):
            snapshot = self.settled()
            # A toast takes its own clicks where it sits, and Escape reaches it only while the
            # stack has the keyboard, so a scenario starts by dismissing it as a person would.
            if snapshot.visible("toast"):
                self.click("toast-dismiss")
                continue
            if not any(
                name_of(element) in ("command-list", "overlay-scrim")
                or name_of(element).startswith("saved-prompt-")
                or name_of(element) == "archive-children"
                for element in snapshot.elements
                if element.get("visible") is True
            ):
                return
            self.key("escape")


def project(app: Person) -> str:
    folder = app.root / "projects" / "person"
    folder.mkdir(parents=True)
    (folder / "README.md").write_text("person path\n")
    git(folder, "init", "-q")
    git(folder, "add", "-A")
    git(folder, "commit", "-qm", "initial")
    return json.loads(app.run("project", "add", str(folder), "--json"))["project"]["id"]


def thread(
    app: Person,
    project_id: str,
    title: str,
    *,
    program: str = CHILD_PROGRAM,
    link: str = "terminal",
    parent: str | None = None,
) -> str:
    command = [
        "thread",
        "run",
        "--project-id",
        project_id,
        "--program",
        program,
        "--link",
        link,
        "--title",
        title,
        "--environment",
        "project-default",
        "--json",
    ]
    if parent:
        command += ["--parent-thread-id", parent]
    return json.loads(app.run(*command))["thread"]["id"]


def chat(app: Person, project_id: str, title: str) -> str:
    return thread(app, project_id, title, program="opencode", link="acp")


def open_chat(app: Person, thread_id: str) -> Screen:
    snapshot = app.click(f"thread-{thread_id}")
    ok(snapshot.one(f"thread-{thread_id}") is not None, "the chat's row is missing")
    return snapshot


# E4: children made the way an agent makes them, by `kg thread run --parent-thread-id`.
def e4_archive_with_children(app: Person, project_id: str) -> None:
    parent = thread(app, project_id, "Person parent")
    kids = [
        thread(app, project_id, f"Person child {number}", parent=parent)
        for number in (1, 2)
    ]
    app.run("preference", "set", "confirm-archive", "true")
    app.click(f"thread-actions-{parent}")
    app.click("thread-archive")
    snapshot = app.poll(lambda screen: screen.one("archive-children") is not None, 3)
    line = snapshot.one("archive-children")
    ok(line is not None, "archiving a parent with 2 children asked no question")
    ok(
        (line.get("label") or "") == "Also archives 2 child threads.",
        f"the question names the children wrongly: {line.get('label')!r}",
    )
    app.key("enter")
    snapshot = app.until(
        lambda screen: not any(
            screen.shows_thread(thread_id) for thread_id in (parent, *kids)
        ),
        "all three to leave the list",
        5,
    )
    left = [thread_id for thread_id in (parent, *kids) if snapshot.shows_thread(thread_id)]
    ok(not left, f"archiving the parent left {len(left)} of its threads in the list")


# E7: Enter on a saved prompt must send it to a chat thread, not the terminal's send.
def e7_saved_prompt_in_chat(app: Person, project_id: str) -> None:
    target = chat(app, project_id, "Person saved prompt chat")
    open_chat(app, target)
    body = "Reply with the word ready"
    prompt = json.loads(
        app.run("saved-prompt", "add", "Person prompt", body, "--json")
    )["saved-prompt"]["id"]
    app.key(f"{SECONDARY}-shift-i")
    snapshot = app.until(
        lambda screen: screen.one(f"saved-prompt-{prompt}") is not None,
        "the saved prompts list",
        20,
    )
    app.click(f"saved-prompt-{prompt}")
    app.key("enter")
    snapshot = app.poll(
        lambda screen: screen.message_with(body) is not None
        or screen.one(f"saved-prompt-{prompt}") is None,
        5,
    )
    ok(
        snapshot.message_with(body) is not None,
        "Enter on a saved prompt in a chat sent no message",
    )
    words = [
        element.get("label") or ""
        for element in snapshot.elements
        if element.get("visible") is True
    ]
    ok(
        not any("not found" in label.lower() for label in words),
        "Enter on a saved prompt in a chat said the thread was not found",
    )


# E1+E2: a live turn with a message between two steps keeps one mark, and its time counts.
def e1_e2_live_turn(app: Person, project_id: str) -> None:
    target = chat(app, project_id, "Person live chat")
    open_chat(app, target)
    app.run("thread", "send", target, "--", "steps")
    snapshot = app.watch(
        lambda screen: screen.message_with("The first step is done.") is not None
        and any(
            (turn.get("value") or "").endswith("busy")
            for turn in screen.prefixed("chat-turn-")
        ),
        12,
    )
    problems: list[str] = []

    def heard(step: Screen) -> None:
        try:
            sound(step)
        except TaskFailed as error:
            problems.append(str(error))

    heard(snapshot)
    marks = snapshot.working_marks()
    if len(marks) != 1 and not any("working mark" in problem for problem in problems):
        problems.append(
            f"the live turn shows {len(marks)} working marks: "
            + ", ".join(name_of(mark) for mark in marks)
        )
    metas = [
        element
        for element in snapshot.prefixed("chat-row-turn-meta-")
        if element.get("label")
    ]
    if not metas:
        problems.append("the live turn shows no time")
    else:
        before = span_seconds(metas[-1]["label"])
        time.sleep(2)
        later = app.settled()
        heard(later)
        metas = [
            element
            for element in later.prefixed("chat-row-turn-meta-")
            if element.get("label")
        ]
        after = span_seconds(metas[-1]["label"]) if metas else before
        if after <= before:
            problems.append(
                f"the live turn's time is frozen at {before} s with no new event "
                f"({after} s after 2 s)"
            )
    if problems:
        raise TaskFailed("; ".join(dict.fromkeys(problems)))


# E3: a person's 400-character unbroken line stays inside its bubble.
def e3_long_line(app: Person, project_id: str) -> None:
    target = chat(app, project_id, "Person long line chat")
    open_chat(app, target)
    app.run("thread", "send", target, "--", LONG_LINE)
    snapshot = app.until(
        lambda screen: screen.message_with(LONG_LINE) is not None,
        "the person's long message",
        8,
    )
    pairs = [
        words
        for words in snapshot.prefixed(CONTAIN[0])
        if snapshot.one(CONTAIN[1] + snapshot.suffix(words)) is not None
    ]
    ok(pairs, "the person's message has no bubble to compare its words with")
    for words in pairs:
        bubble = snapshot.one(CONTAIN[1] + snapshot.suffix(words))
        ok(
            snapshot.inside(words, bubble),
            f"the 400-character line leaves its bubble by "
            f"{words['bounds']['x'] + words['bounds']['width'] - bubble['bounds']['x'] - bubble['bounds']['width']:.0f} px",
        )


# E5: a copy in the chat transcript says Copied. The clear-highlight half has no observed element.
def e5_copy_in_chat(app: Person, project_id: str) -> None:
    target = chat(app, project_id, "Person copy chat")
    open_chat(app, target)
    app.run("thread", "send", target, "--", "copy one")
    app.until(lambda screen: len(screen.prefixed(CONTAIN[1])) >= 1, "a first message", 8)
    app.run("thread", "send", target, "--", "copy two")
    snapshot = app.until(
        lambda screen: len(screen.prefixed(CONTAIN[1])) >= 2, "a second message", 8
    )
    bubbles = sorted(snapshot.prefixed(CONTAIN[1]), key=lambda one: one["bounds"]["y"])
    app.drag(name_of(bubbles[0]), name_of(bubbles[1]))
    snapshot = app.settled()
    # A copy says its one word in the window's toast wherever its words came from.
    copied = snapshot.one("toast-message")
    ok(
        copied is not None and copied.get("label") == "Copied",
        "copying the transcript's words said nothing",
    )
    raise Skipped(
        "Copied shows, but clearing the highlight has no element in kg ui snapshot; "
        "a_drag_across_the_transcript_copies_its_words_in_reading_order covers that half"
    )


# E10: 40 threads show the scroll bar, which must not cover a row's action button.
def e10_many_threads(app: Person, project_id: str) -> None:
    thread(app, project_id, "Person row 01", program="true")
    newest = ""
    for number in range(2, 41):
        newest = thread(app, project_id, f"Person row {number:02d}", program="true")
    # The list draws only the rows its window shows, so the click lands on the newest, the one a
    # person sees without scrolling.
    snapshot = app.click(f"thread-{newest}")
    ok(snapshot.one(f"thread-{newest}") is not None, "the newest row is missing")
    bars = snapshot.prefixed(APART[0])
    buttons = snapshot.prefixed(APART[1])
    if not bars:
        raise Unproven(
            "40 threads scroll, but threads-scroll-strip is not an element in kg ui snapshot "
            f"({len(buttons)} row action buttons are observed); builds before the scroll gutter "
            "draw the bar inside the rows, so the overlap cannot be measured"
        )
    ok(buttons, "no row action button is shown to compare with the scroll bar")
    covered = [
        (bar, button) for bar in bars for button in buttons if snapshot.overlaps(bar, button)
    ]
    ok(
        not covered,
        "the scroll bar covers the row action "
        + ", ".join(name_of(button) for _, button in covered[:3]),
    )


# E12: the program card stays inside the form's column, and a folder with no choice still offers
# `Run as` for an agent that answers ACP.
def e12_program_card_and_run_as(app: Person, project_id: str) -> None:
    for number in range(8):
        app.run("program", "save", f"Person {number:02}", "sleep 100000")
    app.run("program", "save", "Person ACP", "opencode acp")
    app.click(f"project-new-{project_id}")
    screen = app.until(lambda s: s.one("program-more") is not None, "the program row")
    opener = screen.one("program-more")
    caption = opener.get("label") or ""
    ok(
        caption.endswith("more programs") and caption.split()[0].isdigit(),
        "the programs do not overflow the row, so the card cannot be reached: " + caption,
    )
    screen = app.click("program-more")
    screen = app.until(lambda s: s.visible("program-list-card"), "the program card")
    card = screen.one("program-list-card")
    column = screen.one("start-fields")
    ok(card is not None and column is not None, "the card or the form's column is missing")
    ok(screen.inside(card, column), f"the card {name_of(card)} leaves the column {name_of(column)}")
    rows = screen.prefixed("program-option-")
    ok(rows, "the card draws no program row")
    for row in rows:
        height = row["bounds"]["height"]
        ok(abs(height - 28) < 0.5, f"a program row is {height} high, not 28")
    screen = app.key("escape")
    screen = app.until(lambda s: not s.visible("program-list-card"), "the card closing")
    ok(screen.visible("start-cancel"), "Escape left the form with the card open")
    # A Personal folder has no folder choice, and still leaves the agent's own mode reachable.
    screen = app.click("start-cancel")
    if screen.visible("setup-guide-dismiss"):
        app.click("setup-guide-dismiss")
    app.click("new-personal-thread")
    screen = app.until(lambda s: s.one("program-more") is not None, "the Personal program row")
    app.click("program-more")
    app.until(lambda s: s.visible("program-list"), "the Personal card")
    screen = app.click("program-option-saved-Person ACP")
    ok(
        screen.visible("start-change"),
        "a Personal folder with an ACP program draws no Change, so Run as is unreachable",
    )
    app.click("start-change")
    screen = app.until(lambda s: s.visible("run-as-terminal"), "Run as in a Personal folder")
    app.click("run-as-terminal")
    app.until(
        lambda s: (s.one("start-summary") or {}).get("label", "").startswith("Terminal"),
        "the sentence saying Terminal",
    )


# E11: a tool call left open across a restart must not leave the thread busy.
def e11_restart_mid_turn(app: Person, project_id: str) -> None:
    target = chat(app, project_id, "Person restart chat")
    open_chat(app, target)
    app.run("thread", "send", target, "--", "hold")
    app.until(
        lambda screen: any(
            (turn.get("value") or "").endswith("busy")
            for turn in screen.prefixed("chat-turn-")
        ),
        "the stand-in's tool call",
        8,
    )
    app.restart()
    time.sleep(10)
    snapshot = app.click(f"thread-{target}")
    ok(snapshot.one(f"thread-{target}") is not None, "the thread's row after the restart is missing")
    marks = snapshot.working_marks()
    ok(
        not marks,
        "the chat still shows a working mark 10 s after the restart with no agent working: "
        + ", ".join(name_of(mark) for mark in marks),
    )


# E8: the divider has no observed element, so `kg ui drag` cannot reach it.
def e8_divider(app: Person, project_id: str) -> None:
    raise Skipped(
        "resizable-handle-1 is not an element in kg ui snapshot, so kg ui drag cannot reach "
        "the divider; the_left_sidebar_narrows_after_it_widens covers it in GPUI"
    )


# E13: the drawer is widened by its left edge, which kg ui cannot drag, so the drag is in GPUI.
# Full screen is a button, so it is driven here: it gives the drawer the window and the page back.
def e13_drawer_full_screen(app: Person, project_id: str) -> None:
    target = thread(app, project_id, "Person drawer")
    open_chat(app, target)
    app.click("right-sidebar-toggle")
    app.until(lambda screen: screen.one("right-full") is not None, "the Full screen control", 8)
    app.click("right-full")
    app.until(lambda screen: screen.one("center") is None, "the page hidden in Full screen", 8)
    app.click("right-full")
    app.until(lambda screen: screen.one("center") is not None, "the page back after Exit full screen", 8)
    raise Skipped(
        "the drawer's left seam has no element in kg ui snapshot, so kg ui drag cannot widen it; "
        "a_dragged_drawer_seam_widens_and_narrows_the_drawer covers that half in GPUI"
    )

SCENARIOS = [
    ("E4", e4_archive_with_children, None),
    ("E7", e7_saved_prompt_in_chat, None),
    ("E1+E2", e1_e2_live_turn, None),
    ("E3", e3_long_line, None),
    ("E5", e5_copy_in_chat, None),
    ("E11", e11_restart_mid_turn, None),
    ("E12", e12_program_card_and_run_as, None),
    ("E10", e10_many_threads, None),
    ("E8", e8_divider, None),
    ("E13", e13_drawer_full_screen, None),
]


def run(app: Person, project_id: str, only: list[str], expect_fail: bool) -> tuple[int, int]:
    failures = 0
    expected = 0
    for name, scenario, branch in SCENARIOS:
        if only and name not in only:
            continue
        app.clear_overlays()
        started = time.monotonic()
        try:
            scenario(app, project_id)
        except Skipped as reason:
            print(f"person: SKIP {name}: {reason}")
        except Unproven as reason:
            print(f"person: UNPROVEN {name}: {reason}")
        except TaskFailed as error:
            if expect_fail and branch:
                expected += 1
                print(f"person: FAIL {name}: {error} (expected until {branch})")
            else:
                failures += 1
                print(f"person: FAIL {name}: {error}")
        else:
            print(f"person: PASS {name} ({time.monotonic() - started:.1f}s)")
    return failures, expected


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="target/debug/kg")
    parser.add_argument("--only", help="comma-separated scenarios: " + ", ".join(s[0] for s in SCENARIOS))
    parser.add_argument("--keep", action="store_true", help="keep the temp folder and its app")
    parser.add_argument("--shots", type=Path, help="write person-*.png screenshots into this folder")
    parser.add_argument(
        "--no-expect-fail",
        action="store_true",
        help="count every FAIL, as an old build without the branch's fixes must",
    )
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.is_file():
        print(f"person: {binary} is missing", file=sys.stderr)
        return 1
    only = [name for name in (args.only or "").split(",") if name]
    unknown = [name for name in only if name not in {scenario[0] for scenario in SCENARIOS}]
    if unknown:
        print(f"person: unknown scenarios: {', '.join(unknown)}", file=sys.stderr)
        return 1

    root = Path(tempfile.mkdtemp(prefix="kagan-person-"))
    print(f"person: {root}")
    app = Person(binary, root)
    try:
        app.start()
        project_id = project(app)
        if args.shots:
            args.shots.mkdir(parents=True, exist_ok=True)
            app.shot(args.shots / "person-start.png")
        failures, expected = run(app, project_id, only, not args.no_expect_fail)
        if failures:
            print(f"person: {failures} scenario(s) failed", file=sys.stderr)
            print(f"person: log {app.log}", file=sys.stderr)
            return 1
        print(f"person: ok ({expected} expected until its branch merges)")
        return 0
    finally:
        if args.keep:
            print(f"person: kept {root}")
        else:
            app.stop()
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
