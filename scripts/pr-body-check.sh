#!/bin/sh
# Reads a pull request body on stdin and checks it against .github/PULL_REQUEST_TEMPLATE.md. HTML comments are ignored.
set -eu

exec python3 -c '
import os
import re
import sys

body = re.sub(r"<!--.*?-->", "", sys.stdin.read(), flags=re.S)
lines = [line.strip() for line in body.splitlines() if line.strip()]
errors = []

sections = ["## What", "## Why", "## How", "## Notes", "## Test plan"]
heads = [line for line in lines if re.match(r"#+ ", line)]
unknown = [h for h in heads if h not in sections]
if unknown:
    errors.append("unknown heading: " + ", ".join(unknown) + " (use only What, Why, How, Notes, Test plan)")
order = [sections.index(h) for h in heads if h in sections]
if heads[:2] != sections[:2]:
    errors.append("the first two headings must be ## What, then ## Why")
elif order != sorted(set(order)):
    errors.append("headings are out of order; the order is What, Why, How, Notes, Test plan")

closes = [i for i, line in enumerate(lines) if re.match(r"Closes\s+(?:[\w.-]+/[\w.-]+)?#\d+", line, re.I)]
if closes and closes[0] != 0:
    errors.append("the Closes line must be the first line of the body")

size = len(body.strip())
if size > 1200:
    errors.append(f"the body is {size} characters outside comments; the limit is 1200")

want = os.environ.get("SIZE_COST", "").strip()
if want and want not in body:
    errors.append(f"the body needs the line: {want}")
if os.environ.get("UI_CHANGED") == "1":
    screens = next((line for line in lines if re.match(r"^Screens:", line)), "")
    if not re.match(r"^Screens: \w", screens):
        errors.append("a crates/ui change needs a \"Screens: <scene>\" line from sh scripts/smoke.sh --scene")
    elif re.search(r"\b(browser|chat)\b", screens) and "skipped" not in screens.lower():
        errors.append(
            "browser and chat page pixels are skipped offscreen; say \"skipped\" on the Screens line so a skipped proof is not counted as proven"
        )

if errors:
    for error in errors:
        print(f"pr-body-check: {error}", file=sys.stderr)
    sys.exit(1)
print("pr-body-check: the body follows the template shape")
' 
