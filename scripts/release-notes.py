#!/usr/bin/env python3
"""Build concise release notes from commits between two revisions."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import unittest
from pathlib import Path

HEADER = re.compile(
    r"^(?P<kind>[a-z]+)(?:\((?P<scope>[^)]*)\))?(?P<breaking>!)?: (?P<summary>.+)$"
)
PR_SUFFIX = re.compile(r"\s*\(#\d+\)\s*$")
WHAT_HEADING = re.compile(r"^##\s+What\s*$", re.IGNORECASE)
ANY_HEADING = re.compile(r"^#{1,6}\s+")
HTML_COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
WHITESPACE = re.compile(r"\s+")
MARKDOWN_IMAGE = re.compile(r"!\[[^\]]*\]\([^)]*\)")
HTML_IMAGE = re.compile(r"<img\b[^>]*>", re.IGNORECASE)
SCREENS_LINE = re.compile(r"^\s*Screens\s*:", re.IGNORECASE)

NEW_TYPES = {"feat"}
FIX_TYPES = {"fix", "perf", "revert"}


def one_line(text: str) -> str:
    return WHITESPACE.sub(" ", text).strip()


def sentence(text: str) -> str:
    text = one_line(text)
    if not text:
        return text
    if text[0].islower():
        text = text[0].upper() + text[1:]
    if text[-1] not in ".!?":
        text += "."
    return text


def what_section(body: str) -> str | None:
    lines = HTML_COMMENT.sub("", body).splitlines()
    start = None
    for index, line in enumerate(lines):
        if WHAT_HEADING.match(line.strip()):
            start = index + 1
            break
    if start is None:
        return None
    collected = []
    for line in lines[start:]:
        if ANY_HEADING.match(line.strip()):
            break
        if SCREENS_LINE.match(line):
            continue
        cleaned = line.strip()
        for bullet in ("- ", "* "):
            if cleaned.startswith(bullet):
                cleaned = cleaned[len(bullet):].lstrip()
                break
        cleaned = MARKDOWN_IMAGE.sub("", cleaned)
        cleaned = HTML_IMAGE.sub("", cleaned)
        if cleaned.strip():
            collected.append(cleaned.strip())
    text = HTML_IMAGE.sub("", " ".join(collected))
    text = MARKDOWN_IMAGE.sub("", text)
    text = one_line(text)
    return text or None


def summary_line(subject: str, body: str) -> tuple[str, str] | None:
    match = HEADER.match(subject.strip())
    if not match:
        return None
    kind = match.group("kind").lower()
    if kind in NEW_TYPES:
        section = "new"
    elif kind in FIX_TYPES:
        section = "fix"
    else:
        return None
    text = what_section(body)
    if text is None:
        text = one_line(PR_SUFFIX.sub("", match.group("summary")))
    return section, sentence(text)


def notes_for_messages(messages: list[str]) -> list[tuple[str, str]]:
    entries = []
    for message in messages:
        normalized = message.replace("\r\n", "\n")
        subject, _, body = normalized.partition("\n")
        entry = summary_line(subject, body)
        if entry is not None:
            entries.append(entry)
    return entries


def format_notes(entries: list[tuple[str, str]]) -> str:
    groups: dict[str, list[str]] = {"new": [], "fix": []}
    for kind, text in entries:
        if text and text not in groups[kind]:
            groups[kind].append(text)
    sections = []
    for kind, heading in (("new", "### New"), ("fix", "### Fixes")):
        if groups[kind]:
            bullets = "\n".join(f"- {text}" for text in groups[kind])
            sections.append(f"{heading}\n\n{bullets}")
    if not sections:
        return ""
    return "\n\n".join(sections) + "\n"


def commit_messages(repo: Path, previous: str, target: str) -> list[str]:
    if not previous:
        return []
    rev_range = f"{previous}..{target or 'HEAD'}"
    listed = subprocess.run(
        ["git", "-C", str(repo), "rev-list", "--first-parent", "--reverse", rev_range],
        check=False,
        capture_output=True,
        text=True,
    )
    if listed.returncode != 0:
        return []
    messages = []
    for sha in listed.stdout.split():
        shown = subprocess.run(
            ["git", "-C", str(repo), "show", "-s", "--format=%B", sha],
            check=False,
            capture_output=True,
            text=True,
        )
        if shown.returncode == 0:
            messages.append(shown.stdout)
    return messages


class Tests(unittest.TestCase):
    def test_what_section_is_extracted_from_a_pull_request(self) -> None:
        message = (
            "feat(ui): add the editorial modal (#12)\n\n"
            "## What\n\n"
            "Adds a centred update card with signed \nrelease notes.\n\n"
            "## Why\n\n"
            "The old menu was cramped.\n"
        )
        self.assertEqual(
            notes_for_messages([message]),
            [
                (
                    "new",
                    "Adds a centred update card with signed release notes.",
                )
            ],
        )

    def test_missing_what_falls_back_to_the_cleaned_title(self) -> None:
        message = "fix(core): keep the sidebar width (#34)\n\n## Why\n\nIt moved.\n"
        self.assertEqual(
            notes_for_messages([message]),
            [("fix", "Keep the sidebar width.")],
        )

    def test_what_strips_comments_and_stops_at_the_next_heading(self) -> None:
        message = (
            "fix: stop the flicker (#5)\n\n"
            "## What\n\n<!-- note -->\nStops the flicker\nin the header.\n\n"
            "## Notes\n\nIgnored.\n"
        )
        self.assertEqual(
            notes_for_messages([message]),
            [("fix", "Stops the flicker in the header.")],
        )

    def test_what_strips_a_leading_bullet(self) -> None:
        self.assertEqual(what_section("## What\n\n- Adds a thing.\n"), "Adds a thing.")
        self.assertEqual(what_section("## What\n\n* Adds a thing.\n"), "Adds a thing.")
        self.assertIsNone(
            what_section(
                "## What\n\n- ![after](https://github.com/user-attachments/assets/abc)\n"
            )
        )

    def test_what_of_multiple_image_only_bullets_falls_back_to_subject(self) -> None:
        body = (
            "## What\n\n"
            "- ![a](https://github.com/user-attachments/assets/a)\n"
            "- ![b](https://github.com/user-attachments/assets/b)\n"
        )
        self.assertIsNone(what_section(body))
        message = "feat(ui): add a card (#7)\n\n" + body
        self.assertEqual(
            notes_for_messages([message]),
            [("new", "Add a card.")],
        )

    def test_what_strips_multiline_html_images(self) -> None:
        body = (
            "## What\n\n"
            "Adds a centred card.\n\n"
            "<img\n"
            '  width="400"\n'
            '  src="https://github.com/user-attachments/assets/def"\n'
            ">\n"
        )
        self.assertEqual(what_section(body), "Adds a centred card.")
        bullets = (
            "## What\n\n"
            "- <img\n"
            '  width="400"\n'
            '  src="https://github.com/user-attachments/assets/a"\n'
            ">\n"
            "- ![b](https://github.com/user-attachments/assets/b)\n"
        )
        self.assertIsNone(what_section(bullets))
        self.assertEqual(
            notes_for_messages(["feat(ui): add a card (#8)\n\n" + bullets]),
            [("new", "Add a card.")],
        )

    def test_what_keeps_an_ordinary_markdown_link(self) -> None:
        self.assertEqual(
            what_section("## What\n\nSee [link](https://example.com).\n"),
            "See [link](https://example.com).",
        )

    def test_what_strips_images_and_screens_lines(self) -> None:
        body = (
            "## What\n\n"
            "Adds a centred card.\n\n"
            "![after](https://github.com/user-attachments/assets/abc)\n"
            '<img width="400" src="https://github.com/user-attachments/assets/def">\n'
            "Screens: threads\n"
            "\n## Why\n\nBecause.\n"
        )
        self.assertEqual(what_section(body), "Adds a centred card.")

    def test_what_of_only_images_and_screens_falls_back_to_subject(self) -> None:
        message = (
            "feat(ui): add a card (#7)\n\n"
            "## What\n\n"
            "![after](https://github.com/user-attachments/assets/abc)\n"
            '<img src="https://github.com/user-attachments/assets/def">\n'
            "screens: threads\n"
        )
        self.assertEqual(
            notes_for_messages([message]),
            [("new", "Add a card.")],
        )
        bulleted = (
            "feat(ui): add a card (#7)\n\n"
            "## What\n\n"
            "- ![after](https://github.com/user-attachments/assets/abc)\n"
        )
        self.assertEqual(
            notes_for_messages([bulleted]),
            [("new", "Add a card.")],
        )

    def test_notes_are_grouped_into_new_and_fixes(self) -> None:
        entries = [
            ("new", "Adds a thing."),
            ("fix", "Fixes another."),
            ("new", "Adds a second."),
        ]
        self.assertEqual(
            format_notes(entries),
            "### New\n\n- Adds a thing.\n- Adds a second.\n\n"
            "### Fixes\n\n- Fixes another.\n",
        )

    def test_internal_and_unconventional_commits_are_skipped(self) -> None:
        messages = [
            "chore: bump deps (#1)\n",
            "docs: explain the update (#2)\n",
            "Update README.\n",
            "Revert \"feat: old thing\"\n",
        ]
        self.assertEqual(notes_for_messages(messages), [])

    def test_empty_input_produces_no_notes(self) -> None:
        self.assertEqual(notes_for_messages([]), [])
        self.assertEqual(format_notes([]), "")


def selftest() -> bool:
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(Tests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    return result.wasSuccessful()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", nargs="?", default="", help="previous release tag")
    parser.add_argument("target", nargs="?", default="HEAD", help="target revision")
    parser.add_argument("--repo", default=".", help="git repository folder")
    parser.add_argument("--selftest", action="store_true", help="run the unit tests")
    args = parser.parse_args(argv)
    if args.selftest:
        return 0 if selftest() else 1
    messages = commit_messages(Path(args.repo), args.previous, args.target)
    sys.stdout.write(format_notes(notes_for_messages(messages)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
