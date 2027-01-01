#!/usr/bin/env python3
import argparse
from collections import Counter
import concurrent.futures
import fnmatch
import hashlib
import importlib.util
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import traceback
from pathlib import Path
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parent.parent

UNSET_ENV = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_QUARANTINE_PATH",
    "GIT_NAMESPACE",
    "KG_PROJECT_ID",
    "KG_THREAD_ID",
)

GLOSSARY_SCOPES = (
    "crates/*/src/*",
    "crates/*/AGENTS.md",
    "crates/core/skills",
    ".agents/skills",
    ".github",
    "AGENTS.md",
    "docs",
    "book",
    ":!docs/CONTEXT.md",
)


def git(root, args, binary=False):
    return subprocess.run(["git", *args], cwd=root, capture_output=True, text=not binary)


def repo_git(root, args):
    return subprocess.run(["git", *args], cwd=root, capture_output=True)


def is_commit(root, ref):
    return git(root, ["rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}"]).returncode == 0


def is_product_file(path, component="crates"):
    parts = path.split("/")
    if len(parts) < 2 or parts[0] != component:
        return False
    name = parts[-1]
    if not name.endswith(".rs"):
        return False
    if name == "tests.rs" or name.endswith("_test.rs"):
        return False
    return not any(part in ("tests", "target") for part in parts[1:-1])


def is_user_facing_ui(path):
    if path.endswith(".md"):
        return False
    if path == "crates/ui/src/host_client.rs" or path.startswith("crates/ui/src/host_client/"):
        return False
    if path.startswith(("crates/ui/", "crates/ui-shared/", "vendor/kit/", "crates/webview/")):
        parts = path.split("/")
        name = parts[-1]
        if name == "tests.rs" or name.endswith("_test.rs") or "tests" in parts[:-1]:
            return False
        return True
    if path.startswith("assets/"):
        return path != "assets/THIRD-PARTY-NOTICES.txt"
    return False


def cmd_ui_changed(root, out, err, paths_text):
    changed = sorted(
        {
            path.strip()
            for path in paths_text.splitlines()
            if path.strip() and is_user_facing_ui(path.strip())
        }
    )
    if not changed:
        return 1
    for path in changed:
        out.write(f"ui-changed: {path}\n")
    return 0


class RepoReader:
    def __init__(self, root, mode="tree", commit=None):
        self.root = Path(root)
        self.mode = mode
        self.commit = commit

    def read_bytes(self, path):
        if self.mode == "tree":
            return (self.root / path).read_bytes()
        if self.mode == "index":
            p = git(self.root, ["show", f":{path}"], binary=True)
            if p.returncode != 0:
                raise FileNotFoundError(path)
            return p.stdout
        p = git(self.root, ["show", f"{self.commit}:{path}"], binary=True)
        if p.returncode != 0:
            raise FileNotFoundError(path)
        return p.stdout

    def read_text(self, path):
        return self.read_bytes(path).decode("utf-8")

    def read_texts(self, paths):
        paths = list(paths)
        if not paths:
            return {}
        if self.mode == "tree":
            return {
                path: (self.root / path).read_text(encoding="utf-8") for path in paths
            }
        if self.mode == "index":
            return {path: self.read_text(path) for path in paths}
        spec = "".join(f"{self.commit}:{path}\n" for path in paths).encode("utf-8")
        p = subprocess.run(
            ["git", "cat-file", "--batch"],
            cwd=self.root,
            input=spec,
            capture_output=True,
        )
        if p.returncode != 0:
            raise RuntimeError(p.stderr.decode("utf-8", "replace").strip())
        data = p.stdout
        result = {}
        position = 0
        for path in paths:
            newline = data.index(b"\n", position)
            header = data[position:newline].decode("utf-8", "replace").split()
            if len(header) < 3 or header[1] == "missing":
                raise FileNotFoundError(path)
            size = int(header[2])
            start = newline + 1
            result[path] = data[start : start + size].decode("utf-8")
            position = start + size + 1
        return result

    def exists(self, path):
        if self.mode == "tree":
            return (self.root / path).is_file()
        spec = f":{path}" if self.mode == "index" else f"{self.commit}:{path}"
        return git(self.root, ["cat-file", "-e", spec]).returncode == 0

    def walk_files(self, component, suffix=""):
        if self.mode == "tree":
            base = self.root / component
            if not base.is_dir():
                return []
            found = []
            for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
                dirnames.sort()
                filenames.sort()
                for name in filenames:
                    if suffix and not name.endswith(suffix):
                        continue
                    full = Path(dirpath) / name
                    if full.is_file():
                        found.append(full.relative_to(self.root).as_posix())
            return sorted(found)
        if self.mode == "index":
            p = repo_git(self.root, ["ls-files", "-z", "--", component])
            if p.returncode != 0:
                return []
            found = [x for x in p.stdout.decode("utf-8", "surrogateescape").split("\0") if x]
        else:
            p = repo_git(
                self.root,
                ["ls-tree", "-r", "-z", "--name-only", self.commit, "--", component],
            )
            if p.returncode != 0:
                return []
            found = [x for x in p.stdout.decode("utf-8", "surrogateescape").split("\0") if x]
        if suffix:
            found = [x for x in found if x.endswith(suffix)]
        return sorted(found)

    def staged_changed(self, pathspec="*.rs"):
        if self.mode != "index":
            return []
        p = repo_git(
            self.root,
            ["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z", "--", pathspec],
        )
        if p.returncode != 0:
            return []
        return sorted(
            x
            for x in p.stdout.decode("utf-8", "surrogateescape").split("\0")
            if x
        )


def product_files(reader, component="crates"):
    return [
        path
        for path in reader.walk_files(component, ".rs")
        if is_product_file(path, component)
    ]


def read_version(root, name):
    return "".join((root / "scripts" / f"{name}-version").read_text(encoding="utf-8").split())


def need_tool(root, name, want, install, prefix, err):
    try:
        p = subprocess.run([name, "--version"], cwd=root, capture_output=True, text=True)
        lines = []
        for line in p.stdout.splitlines():
            fields = line.split()
            if fields:
                lines.append(fields[-1])
        have = "\n".join(lines)
    except FileNotFoundError:
        have = ""
    if not have or have != want:
        err.write(f"{prefix}: need {name} {want}, found {have or 'none'}: {install}\n")
        return False
    return True


def need_ast_grep(root, prefix, err):
    want = read_version(root, "ast-grep")
    install = f"cargo install ast-grep --version {want} --locked"
    try:
        p = subprocess.run(["ast-grep", "--version"], cwd=root, capture_output=True, text=True)
    except FileNotFoundError:
        err.write(f"{prefix}: need ast-grep {want}: {install}\n")
        return False
    if p.returncode != 0:
        err.write(f"{prefix}: need ast-grep {want}: {install}\n")
        return False
    got = p.stdout.rstrip("\n")
    if got != f"ast-grep {want}":
        err.write(f"{prefix}: need ast-grep {want}, found {got}: {install}\n")
        return False
    return True


def resolve_base(root, base_arg, prefix, err):
    if not base_arg:
        p = git(root, ["rev-parse", "--verify", "--quiet", "origin/main"])
        if p.returncode != 0 or not p.stdout.strip():
            err.write(f"{prefix}: origin/main is missing. Fetch it, then run again.\n")
            return None, 1
        main_ref = p.stdout.strip()
        mb = git(root, ["merge-base", main_ref, "HEAD"])
        base = mb.stdout.strip() if mb.returncode == 0 and mb.stdout.strip() else main_ref
    else:
        base = base_arg
    if not is_commit(root, base):
        err.write(f"{prefix}: base {base} is not a commit\n")
        return None, 1
    return base, 0


def cmd_typos(root, out, err):
    want = read_version(root, "typos")
    install = f"cargo install typos-cli --version {want} --locked"
    if not need_tool(root, "typos", want, install, "typos", err):
        return 1
    p = subprocess.run(
        ["typos", "--config", ".config/typos.toml"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.stdout:
        out.write(p.stdout)
    if p.stderr:
        err.write(p.stderr)
    return p.returncode


def cmd_fmt(root, out, err):
    p = subprocess.run(["cargo", "fmt", "--check"], cwd=root, capture_output=True, text=True)
    if p.stdout:
        out.write(p.stdout)
    if p.stderr:
        err.write(p.stderr)
    return p.returncode


def glossary_exceptions(text):
    lines = text.splitlines()
    exc = []
    in_exc = False
    for raw in lines:
        if in_exc:
            if raw.startswith("```"):
                in_exc = False
            elif raw.startswith("#"):
                continue
            elif raw.strip():
                exc.append(raw.strip())
            continue
        if raw.startswith("```glossary-exceptions"):
            in_exc = True
    return exc


def cmd_glossary(root, out, err, base=None):
    if base and not is_commit(root, base):
        err.write(f"glossary-check: base {base} is not a commit\n")
        return 1
    context = root / "docs" / "CONTEXT.md"
    try:
        text = context.read_text(encoding="utf-8")
        lines = text.splitlines()
    except FileNotFoundError:
        err.write("glossary-check: missing glossary-ban block in docs/CONTEXT.md\n")
        return 1
    ban = []
    exc = []
    in_ban = False
    in_exc = False
    for raw in lines:
        if in_ban:
            if raw.startswith("```"):
                in_ban = False
            elif raw.strip():
                ban.append(raw)
            continue
        if in_exc:
            if raw.startswith("```"):
                in_exc = False
            elif raw.startswith("#"):
                continue
            elif raw.strip():
                exc.append(raw.strip())
            continue
        if raw.startswith("```glossary-ban"):
            in_ban = True
        elif raw.startswith("```glossary-exceptions"):
            in_exc = True
    terms = []
    for raw in ban:
        term = raw.split("\t", 1)[0]
        if term:
            terms.append(term)
    if not terms:
        err.write("glossary-check: missing glossary-ban block in docs/CONTEXT.md\n")
        return 1
    hits = []
    for term in terms:
        p = subprocess.run(
            ["git", "grep", "-n", "-i", "-w", "-F", "-e", term, "--", *GLOSSARY_SCOPES],
            cwd=root,
            capture_output=True,
            text=True,
        )
        for line in p.stdout.splitlines():
            if not line:
                continue
            try:
                path, rest = line.split(":", 1)
                line_no, text = rest.split(":", 1)
            except ValueError:
                continue
            hits.append((term, path, line_no, text))
    exceptions = []
    for raw in exc:
        line = raw.strip()
        if not line:
            continue
        parts = line.split("\t")
        if len(parts) < 4:
            err.write(f"glossary-check: bad exception line: {line}\n")
            return 1
        exceptions.append((parts[0], parts[1], parts[2], parts[3]))
    ratchet_fails = []
    if base:
        commit_reader = RepoReader(root, "commit", base)
        if commit_reader.exists("docs/CONTEXT.md"):
            base_counts = {}
            for line in glossary_exceptions(commit_reader.read_text("docs/CONTEXT.md")):
                base_counts[line] = base_counts.get(line, 0) + 1
            current_counts = {}
            for line in exc:
                current_counts[line] = current_counts.get(line, 0) + 1
            for line, count in sorted(current_counts.items()):
                allowed = base_counts.get(line, 0)
                if count > allowed:
                    ratchet_fails.append(
                        f"glossary-check: exception {line!r} is {count}, above the base of "
                        f"{allowed} (glossary exceptions may only go down; new exceptions start at 0)"
                    )
    if ratchet_fails:
        for item in ratchet_fails:
            err.write(f"{item}\n")
        return 1
    failures = []
    used = [False] * len(exceptions)
    for term, path, line_no, text in hits:
        allowed = False
        for index, (t, path_sub, line_sub, _reason) in enumerate(exceptions):
            if t.lower() != term.lower():
                continue
            if path_sub != "*" and path_sub not in path:
                continue
            if line_sub != "*" and line_sub not in text:
                continue
            allowed = True
            used[index] = True
        if not allowed:
            failures.append(f"{path}:{line_no}: {term!r} in {text}")
    stale = [
        f"stale exception (matches no hits): {t}\t{path_sub}\t{line_sub}\t{reason}"
        for (t, path_sub, line_sub, reason), hit in zip(exceptions, used)
        if not hit
    ]
    if failures or stale:
        for item in failures + stale:
            err.write(f"glossary-check: {item}\n")
        return 1
    out.write("glossary-check: no banned terms in scope\n")
    return 0


CLIPPY_SHARED_KEYS = (
    "allow-expect-in-tests",
    "allow-unwrap-in-tests",
    "too-many-lines-threshold",
    "too-many-arguments-threshold",
    "cognitive-complexity-threshold",
)

CLIPPY_SHARED_LISTS = (
    "await-holding-invalid-types",
    "disallowed-types",
    "disallowed-methods",
)


def cmd_clippy_sync(root, out, err):
    root = Path(root)
    try:
        base = tomllib.loads((root / "clippy.toml").read_text(encoding="utf-8"))
    except FileNotFoundError:
        err.write("clippy-sync: missing clippy.toml\n")
        return 1
    except (OSError, tomllib.TOMLDecodeError) as exc:
        err.write(f"clippy-sync: clippy.toml is unreadable: {exc}\n")
        return 1
    errors = []
    for key in CLIPPY_SHARED_KEYS + CLIPPY_SHARED_LISTS:
        if key not in base:
            errors.append(f"clippy.toml is missing {key}")
    for rel in ("crates/ui/clippy.toml", "crates/ui-shared/clippy.toml"):
        path = root / rel
        try:
            local = tomllib.loads(path.read_text(encoding="utf-8"))
        except FileNotFoundError:
            errors.append(f"{rel} is missing")
            continue
        except (OSError, tomllib.TOMLDecodeError) as exc:
            errors.append(f"{rel} is unreadable: {exc}")
            continue
        for key in CLIPPY_SHARED_KEYS:
            if key in base and local.get(key) != base[key]:
                errors.append(f"{rel} {key} differs from root clippy.toml")
        for key in CLIPPY_SHARED_LISTS:
            entries = base.get(key, [])
            local_entries = local.get(key, [])
            if not isinstance(entries, list) or not isinstance(local_entries, list):
                errors.append(f"{rel} {key} must be a list")
                continue
            by_path = {}
            for entry in local_entries:
                if isinstance(entry, dict) and isinstance(entry.get("path"), str):
                    by_path.setdefault(entry["path"], []).append(entry)
            for entry in entries:
                if not isinstance(entry, dict) or not isinstance(entry.get("path"), str):
                    errors.append(f"root clippy.toml {key} has an entry without a path")
                    continue
                path_value = entry["path"]
                matches = by_path.get(path_value, [])
                if not matches:
                    errors.append(f"{rel} {key} is missing {path_value} from root clippy.toml")
                elif entry not in matches:
                    errors.append(
                        f"{rel} {key} entry for {path_value} differs from root clippy.toml"
                    )
    if errors:
        for line in errors:
            err.write(f"clippy-sync: {line}\n")
        return 1
    out.write("clippy-sync: ui and ui-shared clippy.toml match root shared keys\n")
    return 0


def cmd_leftover(root, out, err):
    found = git(
        root,
        [
            "grep",
            "-n",
            "-E",
            r"(#|//) *(TEMP|TEMPORARY|HACK|XXX)([^A-Za-z]|$)",
            "--",
            ":!*.md",
            ":!scripts/check.py",
        ],
    ).stdout.splitlines()
    saves = git(root, ["grep", "-n", "save-if: true", "--", ".github"]).stdout.splitlines()
    lines = [line for line in found + saves if line]
    if lines:
        err.write("leftover-check: remove the experiment before pushing:\n")
        for line in lines:
            err.write(f"{line}\n")
        return 1
    out.write("leftover-check: no experiment markers\n")
    return 0


RUST_TOKEN = re.compile(r'//|/\*|(?:br|cr|r)#*"|(?:b|c)?"|\'')


def blank_rust(segment):
    if "\n" in segment:
        return re.sub(r"[^\n]", " ", segment)
    return " " * len(segment)


def mask_rust(text, keep_strings=False):
    """Replace comments and (unless keep_strings) strings/char literals with spaces, keeping layout."""
    out = []
    i = 0
    chunk = 0
    n = len(text)
    while i < n:
        match = RUST_TOKEN.search(text, i)
        if match is None:
            break
        i = match.start()
        c = text[i]
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            out.append(text[chunk:i])
            end = text.find("\n", i)
            if end == -1:
                end = n
            out.append(" " * (end - i))
            i = end
            chunk = i
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "*":
            out.append(text[chunk:i])
            depth = 1
            j = i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.append(blank_rust(text[i:j]))
            i = j
            chunk = i
            continue
        raw_off = None
        if text.startswith(("br", "cr"), i):
            raw_off = i + 2
        elif c == "r" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            raw_off = i + 1
        if raw_off is not None:
            j = raw_off
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                out.append(text[chunk:i])
                close = '"' + "#" * (j - raw_off)
                end = text.find(close, j + 1)
                end = n if end == -1 else end + len(close)
                segment = text[i:end]
                out.append(segment if keep_strings else blank_rust(segment))
                i = end
                chunk = i
                continue
        byte_str = c in ("b", "c") and i + 1 < n and text[i + 1] == '"'
        if c == '"' or byte_str:
            out.append(text[chunk:i])
            start = i
            if byte_str:
                i += 1
            i += 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if text[i] == '"':
                    i += 1
                    break
                i += 1
            segment = text[start:i]
            out.append(segment if keep_strings else blank_rust(segment))
            chunk = i
            continue
        if c == "'" and i + 2 < n and (
            text[i + 1] == "\\" or text[i + 2] == "'"
        ):
            j = i + 1
            if text[j] == "\\":
                j += 2
            else:
                j += 1
            while j < n and text[j] != "'" and text[j] != "\n":
                j += 1
            if j < n and text[j] == "'":
                out.append(text[chunk:i])
                segment = text[i : j + 1]
                out.append(segment if keep_strings else " " * len(segment))
                i = j + 1
                chunk = i
                continue
        i += 1
    out.append(text[chunk:])
    return "".join(out)

def mask_rust_pair(text):
    """Return (comments masked, code masked) in one scan."""
    comments = []
    code = []
    i = 0
    chunk = 0
    n = len(text)
    while i < n:
        match = RUST_TOKEN.search(text, i)
        if match is None:
            break
        i = match.start()
        c = text[i]
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            segment = text[chunk:i]
            comments.append(segment)
            code.append(segment)
            end = text.find("\n", i)
            if end == -1:
                end = n
            blank = " " * (end - i)
            comments.append(blank)
            code.append(blank)
            i = end
            chunk = i
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "*":
            segment = text[chunk:i]
            comments.append(segment)
            code.append(segment)
            depth = 1
            j = i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            blank = blank_rust(text[i:j])
            comments.append(blank)
            code.append(blank)
            i = j
            chunk = i
            continue
        raw_off = None
        if text.startswith(("br", "cr"), i):
            raw_off = i + 2
        elif c == "r" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            raw_off = i + 1
        if raw_off is not None:
            j = raw_off
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                segment = text[chunk:i]
                comments.append(segment)
                code.append(segment)
                close = '"' + "#" * (j - raw_off)
                end = text.find(close, j + 1)
                end = n if end == -1 else end + len(close)
                segment = text[i:end]
                comments.append(segment)
                code.append(blank_rust(segment))
                i = end
                chunk = i
                continue
        byte_str = c in ("b", "c") and i + 1 < n and text[i + 1] == '"'
        if c == '"' or byte_str:
            segment = text[chunk:i]
            comments.append(segment)
            code.append(segment)
            start = i
            if byte_str:
                i += 1
            i += 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if text[i] == '"':
                    i += 1
                    break
                i += 1
            segment = text[start:i]
            comments.append(segment)
            code.append(blank_rust(segment))
            chunk = i
            continue
        if c == "'" and i + 2 < n and (
            text[i + 1] == "\\" or text[i + 2] == "'"
        ):
            j = i + 1
            if text[j] == "\\":
                j += 2
            else:
                j += 1
            while j < n and text[j] != "'" and text[j] != "\n":
                j += 1
            if j < n and text[j] == "'":
                segment = text[chunk:i]
                comments.append(segment)
                code.append(segment)
                segment = text[i : j + 1]
                comments.append(segment)
                code.append(" " * len(segment))
                i = j + 1
                chunk = i
                continue
        i += 1
    tail = text[chunk:]
    comments.append(tail)
    code.append(tail)
    return "".join(comments), "".join(code)


TEST_ITEM_WORDS = {
    "async",
    "auto",
    "const",
    "default",
    "enum",
    "extern",
    "fn",
    "impl",
    "macro",
    "macro_rules",
    "mod",
    "static",
    "struct",
    "trait",
    "type",
    "union",
    "unsafe",
    "use",
}
BLOCK_EXPR_WORDS = {"for", "loop", "match", "while"}
RUST_WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
MACRO_BLOCK = re.compile(
    r"(?:::)?(?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*\s*!\s*\{"
)


def _test_target_kind(code, start):
    n = len(code)
    i = start
    while True:
        while i < n and code[i].isspace():
            i += 1
        if code.startswith("pub", i) and (
            i + 3 >= n or not (code[i + 3].isalnum() or code[i + 3] == "_")
        ):
            i += 3
            j = i
            while j < n and code[j].isspace():
                j += 1
            if j < n and code[j] == "(":
                depth = 0
                while j < n:
                    if code[j] == "(":
                        depth += 1
                    elif code[j] == ")":
                        depth -= 1
                        if depth == 0:
                            j += 1
                            break
                    j += 1
                i = j
            continue
        break
    while i < n and code[i].isspace():
        i += 1
    if i < n and code[i] == "{":
        return "block"
    if MACRO_BLOCK.match(code, i):
        return "block"
    match = RUST_WORD.match(code, i)
    if not match:
        return "list"
    word = match.group(0)
    if word == "if":
        return "if"
    if word in TEST_ITEM_WORDS:
        return "item"
    if word in BLOCK_EXPR_WORDS:
        return "block"
    return "list"


def _generic_end(code, start):
    n = len(code)
    if start + 1 < n and code[start + 1] in "<=":
        return None
    prev = start - 1
    while prev >= 0 and code[prev].isspace():
        prev -= 1
    turbofish = prev >= 1 and code[prev - 1 : prev + 1] == "::"
    attached = start > 0 and (code[start - 1].isalnum() or code[start - 1] == "_")
    qualified = prev < 0 or code[prev] in ":,=({[;" or (
        prev >= 1 and code[prev - 1 : prev + 1] == "=>"
    )
    if not (turbofish or attached or qualified):
        return None
    depth = 1
    paren = bracket = brace = 0
    q = start + 1
    while q < n:
        ch = code[q]
        if ch == "(":
            paren += 1
        elif ch == ")":
            if paren == 0:
                return None
            paren -= 1
        elif ch == "[":
            bracket += 1
        elif ch == "]":
            if bracket == 0:
                return None
            bracket -= 1
        elif ch == "{":
            brace += 1
        elif ch == "}":
            if brace == 0:
                return None
            brace -= 1
        elif paren == 0 and bracket == 0 and brace == 0:
            pair = code[q : q + 2]
            if pair == "->":
                q += 2
                continue
            if pair in ("=>", "<<", "<=", "||", "==", "!=") or ch == ";":
                return None
            if ch == "<":
                depth += 1
            elif ch == ">":
                depth -= 1
                if depth == 0:
                    after = q + 1
                    while after < n and code[after].isspace():
                        after += 1
                    if turbofish:
                        return q
                    if qualified and not attached:
                        return q if code[after : after + 2] == "::" else None
                    if (
                        after >= n
                        or code[after] in ",;)]}>=+{."
                        or code[after : after + 2] == "::"
                    ):
                        return q
                    return None
        q += 1
    return None


def _test_target_end(code, start, kind):
    n = len(code)
    paren = bracket = brace = 0
    saw_arrow = False
    p = start
    while p < n:
        char = code[p]
        if char == "(":
            paren += 1
        elif char == ")":
            if paren > 0:
                paren -= 1
            elif kind == "list" and bracket == 0 and brace == 0:
                return p
        elif char == "[":
            bracket += 1
        elif char == "]":
            if bracket > 0:
                bracket -= 1
            elif kind == "list" and paren == 0 and brace == 0:
                return p
        elif (
            char == "<"
            and kind == "list"
            and paren == 0
            and bracket == 0
            and brace == 0
        ):
            end = _generic_end(code, p)
            if end is not None:
                p = end + 1
                continue
        elif (
            char == "="
            and p + 1 < n
            and code[p + 1] == ">"
            and paren == 0
            and bracket == 0
            and brace == 0
        ):
            saw_arrow = True
            p += 2
            continue
        elif char == "{":
            if (
                brace == 0
                and paren == 0
                and bracket == 0
                and (kind != "list" or saw_arrow)
            ):
                depth = 0
                q = p
                while q < n:
                    if code[q] == "{":
                        depth += 1
                    elif code[q] == "}":
                        depth -= 1
                        if depth == 0:
                            break
                    q += 1
                end = min(q + 1, n)
                if kind == "if":
                    nxt = end
                    while nxt < n and code[nxt].isspace():
                        nxt += 1
                    if code.startswith("else", nxt) and (
                        nxt + 4 >= n
                        or not (code[nxt + 4].isalnum() or code[nxt + 4] == "_")
                    ):
                        p = nxt + 4
                        continue
                return end
            brace += 1
        elif char == "}":
            if brace > 0:
                brace -= 1
            elif paren == 0 and bracket == 0:
                return p
        elif char in ",;" and paren == 0 and bracket == 0 and brace == 0:
            if char == ";" or kind == "list":
                return p + 1
        p += 1
    return None


def test_item_ranges(text):
    if "test" not in text:
        return []
    comments, code = mask_rust_pair(text)
    n = len(comments)
    ranges = []
    i = 0
    while i < n:
        i = code.find("#", i)
        if i == -1:
            break
        j = i + 1
        if j < n and code[j] == "!":
            j += 1
        if j >= n or code[j] != "[":
            i += 1
            continue
        depth = 0
        k = j
        while k < n:
            if comments[k] == "[":
                depth += 1
            elif comments[k] == "]":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        if k >= n:
            i += 1
            continue
        content = comments[j + 1 : k]
        test_attr = bool(
            re.match(r"\s*(?:[A-Za-z_][\w:]*::)?test(?:\s*\([^]]*\))?\s*$", content)
        ) or (
            re.search(r"\bcfg\s*\(", content)
            and re.search(r"\btest\b", content)
            and not re.search(r"\bcfg\s*\(\s*not\b", content)
        )
        if not test_attr:
            i = k + 1
            continue
        if comments[i : i + 2] == "#!":
            ranges.append((i, n))
            i = n
            continue
        item = k + 1
        while item < n:
            if code[item].isspace():
                item += 1
                continue
            if code[item] == "#":
                m = item + 1
                if m < n and code[m] == "[":
                    depth = 0
                    while m < n:
                        if code[m] == "[":
                            depth += 1
                        elif code[m] == "]":
                            depth -= 1
                            if depth == 0:
                                break
                        m += 1
                    item = m + 1
                    continue
            break
        end = _test_target_end(code, item, _test_target_kind(code, item))
        if end is None:
            i = k + 1
            continue
        ranges.append((i, end))
        i = max(end, k + 1)
    return ranges


def strip_test_items(text):
    """Remove items gated on test or feature test, preserving line numbers."""
    ranges = test_item_ranges(text)
    if not ranges:
        return text
    out = list(text)
    for start, end in ranges:
        for idx in range(start, end):
            if out[idx] != "\n":
                out[idx] = " "
    return "".join(out)


def test_line_ranges(text):
    out = []
    for start, end in test_item_ranges(text):
        a = text.count("\n", 0, start) + 1
        b = text.count("\n", 0, max(start, end - 1)) + 1
        out.append((a, b))
    return out


def path_is_test(rel):
    parts = rel.split("/")
    return (
        "tests" in parts
        or parts[-1] in ("tests.rs", "test_support.rs")
        or parts[-1].endswith("_test.rs")
    )


def line_is_test(rel, line, cache):
    if path_is_test(rel):
        return True
    if rel not in cache:
        try:
            text = Path(rel).read_text(encoding="utf-8") if Path(rel).is_absolute() else None
        except OSError:
            text = None
        cache[rel] = text
    text = cache.get(rel)
    if text is None:
        return False
    return any(a <= line <= b for a, b in test_line_ranges(text))


def extract_call_argument(text):
    start = text.find("(")
    end = text.rfind(")")
    if start == -1 or end <= start:
        return ""
    return text[start + 1 : end].strip()


def string_literals(text):
    return [
        bytes(m.group(1), "utf-8").decode("unicode_escape")
        for m in re.finditer(r'"((?:[^"\\]|\\.)*)"', text, re.S)
    ]


def single_string_literal(arg):
    m = re.fullmatch(r'"((?:[^"\\]|\\.)*)"', arg.strip(), re.S)
    if not m:
        return None
    try:
        return bytes(m.group(1), "utf-8").decode("unicode_escape")
    except UnicodeDecodeError:
        return None


def cmd_test_env(root, out, err):
    if not need_ast_grep(root, "test-env-check", err):
        return 1
    reviewed = {
        "KG_TEST_DEFAULTS": "a test starts itself again as a child with this set",
        "KG_TEST_ID_HINT": "a test starts itself again as a child with this set",
        "KG_FAKE_PI_DIR": "a test starts itself again as a fake Pi agent with this set",
        "KAGAN_LOCALE_TEST": "a test starts itself again as a child with this set",
        "KAGAN_PROXY_ENV_TEST": "a test starts itself again as a child with this set",
        "KAGAN_STALE_ENV_TEST": "a test starts itself again as a child with this set",
        "KAGAN_SSH_REWRITE_TEST": "a test starts itself again as a child with this set",
        "KG_SOCKET": "saved before a test sets it, then restored",
        "KG_ENVIRONMENT_ID": "saved before a test sets it, then restored",
        "KG_DATA_DIR": "saved before a test sets it, then restored",
        "KG_NO_START": "saved before a test sets it, then restored",
        "KG_UPDATE_CLI": "the developer's switch that rewrites book/src/cli.md",
        "KG_UPDATE_KEYS": "the developer's switch that rewrites book/src/keys.md",
        "KG_UPDATE_SCHEMAS": "the developer's switch that rewrites wire-frame and manifest-schema fixtures",
    }
    dynamic_reviewed = {
        ("crates/core/src/host/program_test.rs", "std::env::var_os(super::home_variable())"): (
            1,
            "the test compares the home variable with the same helper the product reads",
        ),
        ("crates/kg/src/tests/socket.rs", "std::env::var_os(key)"): (
            2,
            "set_env and unset_env save the variable they set or remove",
        ),
        ("crates/plugins/src/tests.rs", "std::env::var_os(key)"): (
            1,
            "home reads HOME or USERPROFILE, never a KG variable",
        ),
        ("crates/plugins/src/tests/host.rs", "std::env::var_os(name)"): (
            1,
            "the test checks PATH, HOME and the other listed environment names",
        ),
        ("crates/plugins/src/tests/network.rs", "std::env::var_os(key)"): (
            1,
            "ProxyEnv saves the proxy variables it sets",
        ),
        ("crates/process/src/tests.rs", "std::env::var(name)"): (
            1,
            "the seal test reads GIT_CONFIG_NOSYSTEM, TZ and TMPDIR",
        ),
    }
    p = subprocess.run(
        [
            "ast-grep",
            "scan",
            "-c",
            ".config/sgconfig.yml",
            "--filter",
            "^test-env$",
            "--json=stream",
            "crates",
        ],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.returncode > 1 or (p.returncode not in (0, 1)):
        if p.stderr:
            err.write(p.stderr)
        err.write("test-env-check: ast-grep could not scan\n")
        return 1
    errors = []
    reads = 0
    dynamic_seen = {}
    source_cache = {}
    ast_offsets = set()
    for raw in p.stdout.splitlines():
        if not raw.strip():
            continue
        try:
            hit = json.loads(raw)
        except json.JSONDecodeError:
            continue
        file_name = hit.get("file", "")
        try:
            rel = Path(file_name).resolve().relative_to(Path(root).resolve()).as_posix()
        except ValueError:
            rel = file_name.replace(os.sep, "/")
        line = hit.get("range", {}).get("start", {}).get("line", 0) + 1
        source_path = Path(root) / rel
        if rel not in source_cache:
            try:
                source_cache[rel] = source_path.read_text(encoding="utf-8")
            except OSError:
                source_cache[rel] = ""
        if line_is_test(rel, line, source_cache):
            reads += 1
            ast_offsets.add((rel, hit.get("range", {}).get("byteOffset", {}).get("start")))
            text = hit.get("text", "")
            arg = extract_call_argument(text)
            literals = string_literals(arg)
            names = sorted(
                {
                    m.group(0)
                    for lit in literals
                    for m in re.finditer(
                        r"(?<![A-Za-z0-9_])(?:KG|KAGAN)_[A-Z0-9_]*", lit
                    )
                }
            )
            if names:
                for name in names:
                    if name not in reviewed:
                        errors.append(
                            f"test-env-check: {rel}:{line}: a test reads {name}, "
                            "which it did not set. Set it in the test, or review it and add it to REVIEWED."
                        )
                continue
            literal = single_string_literal(arg)
            if literal is not None:
                continue
            normalized = " ".join(text.split())
            key = (rel, normalized)
            dynamic_seen[key] = dynamic_seen.get(key, 0) + 1
            allowed, reason = dynamic_reviewed.get(key, (0, ""))
            if dynamic_seen[key] > allowed:
                errors.append(
                    f"test-env-check: {rel}:{line}: a test reads an env var through a "
                    f"dynamic expression ({normalized}); use a literal or review the dynamic site"
                )
    call_pattern = re.compile(
        r"(?<![\w.])(?:[A-Za-z_]\w*::)*(?:var|var_os)\s*\("
    )
    for path in sorted((Path(root) / "crates").glob("**/*.rs")):
        try:
            text = path.read_text(encoding="utf-8")
        except OSError:
            continue
        if "var" not in text:
            continue
        rel = path.relative_to(root).as_posix()
        if path_is_test(rel):
            test_ranges = None
        else:
            test_ranges = test_line_ranges(text)
            if not test_ranges:
                continue
        masked = mask_rust(text)
        char_cursor = 0
        byte_cursor = 0
        for match in call_pattern.finditer(masked):
            byte_cursor += len(text[char_cursor : match.start()].encode("utf-8"))
            char_cursor = match.start()
            if (rel, byte_cursor) in ast_offsets:
                continue
            line = masked.count("\n", 0, match.start()) + 1
            if test_ranges is not None and not any(
                start <= line <= end for start, end in test_ranges
            ):
                continue
            open_at = match.end() - 1
            depth = 0
            at = open_at
            while at < len(masked):
                if masked[at] == "(":
                    depth += 1
                elif masked[at] == ")":
                    depth -= 1
                    if depth == 0:
                        break
                at += 1
            call = text[match.start() : at + 1]
            arg = extract_call_argument(call)
            literals = string_literals(arg)
            names = sorted(
                {
                    found.group(0)
                    for lit in literals
                    for found in re.finditer(
                        r"(?<![A-Za-z0-9_])(?:KG|KAGAN)_[A-Z0-9_]*", lit
                    )
                }
            )
            if names:
                for name in names:
                    if name not in reviewed:
                        errors.append(
                            f"test-env-check: {rel}:{line}: a test reads {name}, "
                            "which it did not set. Set it in the test, or review it and add it to REVIEWED."
                        )
                continue
            if single_string_literal(arg) is not None:
                continue
            normalized = " ".join(call.split())
            key = (rel, normalized)
            dynamic_seen[key] = dynamic_seen.get(key, 0) + 1
            allowed, reason = dynamic_reviewed.get(key, (0, ""))
            if dynamic_seen[key] > allowed:
                errors.append(
                    f"test-env-check: {rel}:{line}: a test reads an env var through a "
                    f"macro or an expression the AST rule misses ({normalized}); review the site"
                )
    if errors:
        for line in errors:
            err.write(f"{line}\n")
        return 1
    out.write(
        f"test-env-check: AST checked {reads} reads in tests "
        f"({len(reviewed)} reviewed names, {len(dynamic_seen)} dynamic sites)\n"
    )
    return 0


def reachability_corpus_text(raw, stripped=None):
    text = strip_test_items(raw) if stripped is None else stripped
    masked = mask_rust(text)
    masked = re.sub(r"(?ms)^[ \t]*pub[ \t]+use[ \t]+[^;]+;", "", masked)
    return masked


def pub_use_names(statement):
    body = statement.split("use", 1)[1].strip().rstrip(";").strip()
    names = []
    if "{" in body:
        rest = body.partition("{")[2].rsplit("}", 1)[0]
        parts = rest.split(",")
    else:
        parts = [body]
    for part in parts:
        part = part.strip()
        if not part or part == "*" or part.endswith("::*"):
            continue
        if " as " in part:
            original, alias = [x.strip() for x in part.split(" as ", 1)]
            original = original.split("::")[-1].strip()
            if alias and re.fullmatch(r"[A-Za-z_]\w*", alias):
                names.append((alias, original))
        else:
            name = part.split("::")[-1].strip()
            if name and re.fullmatch(r"[A-Za-z_]\w*", name):
                names.append((name, name))
    return names


def cmd_reachability(root, out, err):
    root = Path(root)
    targets = ("client", "core", "protocol", "plugins", "ui", "ui-shared")
    all_files = {}
    active_kg = set()
    for path in sorted((root / "crates").glob("*/src/**/*.rs")):
        rel = path.relative_to(root).as_posix()
        parts = rel.split("/")
        if "tests" in parts or parts[-1] in ("tests.rs", "test_support.rs", "build.rs") or parts[-1].endswith("_test.rs"):
            continue
        if parts[1] not in targets and parts[1] != "kg":
            continue
        raw = path.read_text(encoding="utf-8")
        stripped = strip_test_items(raw)
        ref = reachability_corpus_text(raw, stripped)
        decls = {}
        for match in re.finditer(
            r"(?m)^[ \t]*pub[ \t]+(?:unsafe[ \t]+|async[ \t]+|const[ \t]+)*"
            r"(fn|struct|enum|trait|type|const|static|mod|union)[ \t]+([A-Za-z_]\w*)",
            ref,
        ):
            decls.setdefault(match.group(2), []).append(match.group(1))
        exports = []
        for match in re.finditer(r"(?ms)^[ \t]*pub[ \t]+use[ \t]+[^;]+;", stripped):
            for exported, original in pub_use_names(match.group(0)):
                exports.append((exported, original))
        all_files[rel] = {
            "raw": raw,
            "ref": ref,
            "tokens": Counter(re.findall(r"[A-Za-z_][A-Za-z0-9_]*", ref)),
            "decls": decls,
            "exports": exports,
            "crate": parts[1],
        }
        if parts[1] == "kg":
            active_kg.add(rel)
    decl_files = {}
    for rel, info in all_files.items():
        if info["crate"] not in targets:
            continue
        for name in info["decls"]:
            decl_files.setdefault(name, set()).add(rel)
    name_to_files = {name: set(paths) for name, paths in decl_files.items()}
    required = []
    for rel, info in all_files.items():
        if info["crate"] not in targets:
            continue
        for name, kinds in info["decls"].items():
            for kind in kinds:
                required.append((rel, kind, name))
        for exported, original in info["exports"]:
            required.append((rel, "use", exported))
            paths = decl_files.get(original) or decl_files.get(exported)
            if paths:
                name_to_files.setdefault(exported, set()).update(paths)
            else:
                name_to_files.setdefault(exported, set()).add(rel)
    module_children = {}
    for rel, info in all_files.items():
        directory = rel.rsplit("/", 1)[0]
        base = rel.rsplit("/", 1)[-1]
        stem = base[:-3]
        search_dirs = [directory]
        if stem not in ("lib", "main", "mod"):
            search_dirs.append(f"{directory}/{stem}")
        children = []
        for match in re.finditer(
            r"(?m)^[ \t]*(?:pub(?:[ \t]*\([^)]*\))?[ \t]+)?mod[ \t]+([A-Za-z_]\w*)[ \t]*;",
            info["ref"],
        ):
            name = match.group(1)
            for folder in search_dirs:
                for cand in (f"{folder}/{name}.rs", f"{folder}/{name}/mod.rs"):
                    if cand in all_files:
                        children.append(cand)
                        break
        module_children[rel] = children
    active = set()
    active_tokens = Counter()
    active_decls = {}

    def add_active(rel):
        info = all_files[rel]
        active_tokens.update(info["tokens"])
        for name, kinds in info["decls"].items():
            active_decls[name] = active_decls.get(name, 0) + len(kinds)

    for rel in active_kg:
        active.add(rel)
        add_active(rel)
    changed = True
    while changed:
        changed = False
        for rel in list(active):
            for child in module_children.get(rel, ()):
                if child not in active:
                    active.add(child)
                    add_active(child)
                    changed = True
        for name, paths in name_to_files.items():
            if active_tokens[name] <= active_decls.get(name, 0):
                continue
            for path in paths:
                if path not in active:
                    active.add(path)
                    add_active(path)
                    changed = True
    failures = []
    seen = set()
    for path, kind, name in required:
        if (path, name) in seen:
            continue
        seen.add((path, name))
        if kind == "mod":
            directory = path.rsplit("/", 1)[0]
            if any(
                candidate in active
                for candidate in (
                    f"{directory}/{name}.rs",
                    f"{directory}/{name}/mod.rs",
                )
            ):
                continue
        if active_tokens[name] <= active_decls.get(name, 0):
            failures.append(
                f"reachability: {path}: pub {kind} {name} has no non-test caller reachable from crates/kg/src/main.rs"
            )
    if failures:
        for line in sorted(set(failures)):
            err.write(f"{line}\n")
        return 1
    out.write(
        f"reachability: {len(seen)} public modules and entrypoints have non-test callers reachable from crates/kg/src/main.rs\n"
    )
    return 0


CYCLE_BASELINE_REL = ".config/module-cycles-baseline.txt"
RUST_CRATE_PATH = re.compile(
    r"(?<![\w$])(?:crate|self|super)(?:::[A-Za-z_][A-Za-z0-9_]*)+"
)
PUB_IN = re.compile(r"\bpub\s*\(\s*in\s+[^)]+\)")


def module_cycle_files(reader):
    files = []
    for path in reader.walk_files("crates", ".rs"):
        parts = path.split("/")
        if len(parts) < 4 or parts[0] != "crates" or parts[2] != "src":
            continue
        if not is_product_file(path, "crates"):
            continue
        if parts[-1] == "test_support.rs":
            continue
        files.append(path)
    return sorted(files)


def module_source_info(path, crate_paths):
    parts = path.split("/")
    crate = parts[1]
    rel = parts[3:]
    if rel[0] == "bin" and len(rel) >= 2:
        if len(rel) == 2 and rel[1].endswith(".rs"):
            root_dir = f"crates/{crate}/src/bin"
            root_file = path
            module = []
        else:
            name = rel[1]
            root_dir = f"crates/{crate}/src/bin/{name}"
            root_file = next(
                (
                    cand
                    for cand in (
                        f"{root_dir}/main.rs",
                        f"crates/{crate}/src/bin/{name}.rs",
                    )
                    if cand in crate_paths
                ),
                path,
            )
            rest = rel[2:]
            if rest and rest[-1] in ("main.rs", "mod.rs"):
                module = rest[:-1]
            elif rest:
                module = rest[:-1] + [rest[-1][:-3]]
            else:
                module = []
        return root_dir, module, root_file
    root_dir = f"crates/{crate}/src"
    if path == f"{root_dir}/main.rs":
        root_file = path
    elif f"{root_dir}/lib.rs" in crate_paths:
        root_file = f"{root_dir}/lib.rs"
    else:
        root_file = f"{root_dir}/main.rs"
    if rel[-1] in ("lib.rs", "main.rs", "mod.rs"):
        module = rel[:-1]
    else:
        module = rel[:-1] + [rel[-1][:-3]]
    return root_dir, module, root_file


def resolve_module_path(parts, source, crate_paths, module=None):
    parts = [part for part in parts if part and part not in ("as", "*")]
    if not parts:
        return None
    base_module = source["module"] if module is None else module
    head = parts[0]
    if head == "crate":
        base = []
        rest = parts[1:]
    elif head == "self":
        base = list(base_module)
        rest = parts[1:]
    elif head == "super":
        base = list(base_module)
        rest = parts
        while rest and rest[0] == "super":
            if not base:
                return None
            base = base[:-1]
            rest = rest[1:]
    else:
        return None
    if any(segment == "super" for segment in rest):
        return None
    candidate = base + rest
    root_dir = source["root_dir"]
    for size in range(len(candidate), 0, -1):
        folder = root_dir + "/" + "/".join(candidate[:size])
        for file_path in (folder + ".rs", folder + "/mod.rs"):
            if file_path in crate_paths:
                return file_path
    if len(candidate) <= 1:
        root_file = source["root_file"]
        if root_file in crate_paths:
            return root_file
    return None


def split_top_level_commas(text):
    parts = []
    depth = 0
    current = []
    for char in text:
        if char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
        if char == "," and depth == 0:
            parts.append("".join(current))
            current = []
        else:
            current.append(char)
    parts.append("".join(current))
    return parts


def parse_use_tree(text):
    text = text.strip()
    if text.startswith("::"):
        text = text[2:].strip()
    if "{" in text:
        brace = text.index("{")
        prefix = text[:brace].strip()
        if prefix.endswith("::"):
            prefix = prefix[:-2]
        end = text.rfind("}")
        inner = text[brace + 1 : end] if end != -1 else text[brace + 1 :]
        base = (
            [segment.strip() for segment in prefix.split("::") if segment.strip()]
            if prefix
            else []
        )
        paths = []
        for entry in split_top_level_commas(inner):
            for sub in parse_use_tree(entry):
                paths.append(base + sub)
        return paths
    text = re.split(r"\s+as\s+", text, maxsplit=1)[0].strip()
    if text.endswith("::*"):
        text = text[:-3]
    if not text or text == "*":
        return []
    segments = [segment.strip() for segment in text.split("::") if segment.strip()]
    return [segments] if segments else []


INLINE_MOD = re.compile(r"(?<![\w$])mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{")


def inline_module_ranges(code):
    ranges = []
    for match in INLINE_MOD.finditer(code):
        open_at = match.end() - 1
        depth = 0
        end = open_at
        while end < len(code):
            char = code[end]
            if char == "{":
                depth += 1
            elif char == "}":
                depth -= 1
                if depth == 0:
                    break
            end += 1
        ranges.append((open_at, end, match.group(1)))
    return ranges


def module_edges(path, text, source, crate_paths):
    code = PUB_IN.sub(
        lambda match: blank_rust(match.group(0)),
        mask_rust(strip_test_items(text)),
    )
    ranges = inline_module_ranges(code)

    def module_at(position):
        names = [
            name
            for open_at, end, name in ranges
            if open_at < position < end
        ]
        return list(source["module"]) + names

    targets = set()
    for match in re.finditer(r"(?<![\w$])use\s+([^;]+);", code):
        module = module_at(match.start())
        for parts in parse_use_tree(match.group(1)):
            target = resolve_module_path(parts, source, crate_paths, module)
            if target and target != path:
                targets.add(target)
    for match in RUST_CRATE_PATH.finditer(code):
        module = module_at(match.start())
        parts = match.group(0).split("::")
        target = resolve_module_path(parts, source, crate_paths, module)
        if target and target != path:
            targets.add(target)
    return targets


def strongly_connected(graph):
    index = 0
    indices = {}
    low = {}
    stack = []
    on_stack = set()
    components = []

    def visit(node):
        nonlocal index
        indices[node] = low[node] = index
        index += 1
        stack.append(node)
        on_stack.add(node)
        for nxt in sorted(graph.get(node, ())):
            if nxt not in indices:
                visit(nxt)
                low[node] = min(low[node], low[nxt])
            elif nxt in on_stack:
                low[node] = min(low[node], indices[nxt])
        if low[node] == indices[node]:
            component = []
            while True:
                item = stack.pop()
                on_stack.remove(item)
                component.append(item)
                if item == node:
                    break
            components.append(sorted(component))

    for node in sorted(graph):
        if node not in indices:
            visit(node)
    return components


def cycle_witness(component, graph):
    members = set(component)
    start = sorted(component)[0]
    parent = {start: None}
    distance = {start: 0}
    queue = [start]
    head = 0
    while head < len(queue):
        node = queue[head]
        head += 1
        for nxt in sorted(graph.get(node, ())):
            if nxt not in members or nxt in parent:
                continue
            parent[nxt] = node
            distance[nxt] = distance[node] + 1
            queue.append(nxt)
    closing = None
    for node, dist in distance.items():
        if node == start or start not in graph.get(node, ()):
            continue
        if closing is None or dist < distance[closing]:
            closing = node
    if closing is None:
        return [start, start]
    path = []
    node = closing
    while node is not None:
        path.append(node)
        node = parent[node]
    path.reverse()
    path.append(start)
    return path


def find_module_cycles(reader):
    files = module_cycle_files(reader)
    by_crate = {}
    for path in files:
        by_crate.setdefault(path.split("/")[1], []).append(path)
    cycles = []
    for crate in sorted(by_crate):
        crate_paths = set(by_crate[crate])
        sources = {}
        graph = {}
        for path in by_crate[crate]:
            root_dir, module, root_file = module_source_info(path, crate_paths)
            sources[path] = {
                "root_dir": root_dir,
                "module": module,
                "root_file": root_file,
            }
            graph[path] = set()
        for path in by_crate[crate]:
            try:
                text = reader.read_text(path)
            except FileNotFoundError:
                continue
            graph[path] = module_edges(path, text, sources[path], crate_paths)
        for component in strongly_connected(graph):
            if len(component) < 2:
                continue
            key = f"{crate}:" + ",".join(component)
            cycles.append((crate, component, graph, key))
    return cycles


def parse_cycle_baseline(text):
    entries = set()
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        crate, separator, rest = line.partition(":")
        if not separator or not crate:
            continue
        paths = frozenset(path for path in rest.split(",") if path)
        entries.add((crate, paths))
    return entries


def cycle_baseline_key(crate, paths):
    return f"{crate}:" + ",".join(sorted(paths))


def cycle_baseline_sort_key(entry):
    crate, paths = entry
    return (crate, sorted(paths))


def cycle_baseline_contains_subset(crate, paths, baseline):
    return any(
        entry_crate == crate and paths <= entry_paths
        for entry_crate, entry_paths in baseline
    )


def relative_to_src(path, crate):
    prefix = f"crates/{crate}/src/"
    return path[len(prefix) :] if path.startswith(prefix) else path


def cmd_module_cycles(root, out, err, base=None, write_baseline=False):
    if base and not is_commit(root, base):
        err.write(f"module-cycles: base {base} is not a commit\n")
        return 1
    reader = RepoReader(root, "tree")
    cycles = find_module_cycles(reader)
    baseline_path = root / CYCLE_BASELINE_REL
    if write_baseline:
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        counts = Counter(crate for crate, _component, _graph, _key in cycles)
        lines = [
            "# Intra-crate module cycles: strongly connected components of product .rs files.",
            "# Format: <crate>:<comma-separated sorted repo-relative paths>. May only go down.",
            "# Regenerate after breaking a cycle: python3 -I scripts/check.py module-cycles --write-baseline",
        ]
        for _crate, _component, _graph, key in sorted(cycles, key=lambda item: item[3]):
            lines.append(key)
        baseline_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        summary = ", ".join(f"{crate} {counts[crate]}" for crate in sorted(counts))
        out.write(
            f"module-cycles: wrote {CYCLE_BASELINE_REL} with {len(cycles)} cycles"
            + (f" ({summary})" if summary else "")
            + "\n"
        )
        return 0
    baseline_text = (
        baseline_path.read_text(encoding="utf-8") if baseline_path.is_file() else ""
    )
    baseline = parse_cycle_baseline(baseline_text)
    errors = []
    current = {
        (crate, frozenset(component))
        for crate, component, _graph, _key in cycles
    }
    for crate, component, graph, key in cycles:
        entry = (crate, frozenset(component))
        if entry in baseline:
            continue
        if cycle_baseline_contains_subset(crate, entry[1], baseline):
            continue
        witness = cycle_witness(component, graph)
        path = " -> ".join(relative_to_src(item, crate) for item in witness)
        errors.append(
            f"new cycle in crate {crate}: {path} ({key}); break the cycle instead of "
            f"adding it to {CYCLE_BASELINE_REL}"
        )
    if base:
        commit_reader = RepoReader(root, "commit", base)
        if commit_reader.exists(CYCLE_BASELINE_REL):
            base_baseline = parse_cycle_baseline(
                commit_reader.read_text(CYCLE_BASELINE_REL)
            )
            for entry in sorted(baseline - base_baseline, key=cycle_baseline_sort_key):
                crate, paths = entry
                if cycle_baseline_contains_subset(crate, paths, base_baseline):
                    continue
                key = cycle_baseline_key(crate, paths)
                errors.append(
                    f"baseline gained {key}, above the base; module cycles may only go down"
                )
    for entry in sorted(baseline - current, key=cycle_baseline_sort_key):
        key = cycle_baseline_key(*entry)
        out.write(f"module-cycles: cycle {key} is gone; lower {CYCLE_BASELINE_REL}\n")
    if errors:
        for line in errors:
            err.write(f"module-cycles: {line}\n")
        return 1
    out.write(f"module-cycles: {len(cycles)} cycles, within the baseline\n")
    return 0


def parse_comment_baseline(text):
    result = {}
    for raw in text.splitlines():
        parts = raw.split()
        key = parts[0] if parts else ""
        value = parts[1] if len(parts) > 1 else ""
        result[key] = int(value) if re.fullmatch(r"[0-9]+", value) else 0
    return result


def inner_doc_ok(path, reader, fails):
    if any(
        fnmatch.fnmatchcase(path, pat)
        for pat in (
            "crates/*/src/lib.rs",
            "crates/*/src/main.rs",
            "crates/*/src/bin/*.rs",
            "crates/*/build.rs",
        )
    ):
        return True
    if "/" in path:
        dir_path, base_name = path.rsplit("/", 1)
    else:
        dir_path, base_name = "", path
    if path.endswith("/mod.rs"):
        name = dir_path.rsplit("/", 1)[-1] if "/" in dir_path else dir_path
        dir_path = dir_path.rsplit("/", 1)[0] if "/" in dir_path else ""
    else:
        name = base_name[:-3] if base_name.endswith(".rs") else base_name
    decl_re = re.compile(
        r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+" + re.escape(name) + r"\s*[;{]"
    )
    pub_re = re.compile(r"^\s*pub(?:\(crate\))?\s")
    found = False
    for cand in (
        f"{dir_path}.rs",
        f"{dir_path}/mod.rs",
        f"{dir_path}/lib.rs",
        f"{dir_path}/main.rs",
    ):
        if not reader.exists(cand):
            continue
        try:
            content = reader.read_text(cand)
        except FileNotFoundError:
            continue
        decls = [line for line in content.split("\n") if decl_re.match(line)]
        if not decls:
            continue
        found = True
        if any(pub_re.match(line) for line in decls):
            return True
    if not found:
        fails.append(
            f"{path}: no module declaration found for this file; check its //! by hand"
        )
    return False


def cmd_comments(root, out, err, staged=False, base=None, counts_only=False):
    if base and not is_commit(root, base):
        err.write(f"comment-check: base {base} is not a commit\n")
        return 1
    if not need_ast_grep(root, "comment-check", err):
        return 1
    reader = RepoReader(root, "index" if staged else "tree")
    if staged:
        listed = reader.staged_changed("*.rs")
    else:
        listed = reader.walk_files("crates", ".rs")
    files = sorted(path for path in listed if is_product_file(path, "crates"))
    if not files:
        if not counts_only:
            out.write("comment-check: 0 product files, 0 comments, within the baseline\n")
        return 0
    texts = {}
    with tempfile.TemporaryDirectory(prefix="check-comments-") as tmp:
        src = Path(tmp) / "src"
        for rel in files:
            content = reader.read_text(rel)
            texts[rel] = content
            dest = src / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(content.encode("utf-8"))
        p = subprocess.run(
            ["ast-grep", "scan", "-c", ".config/sgconfig.yml", "--json=stream", str(src)],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if p.returncode > 1 or (
            p.stderr and "error(s) found" not in p.stderr
        ):
            if p.stderr:
                err.write(p.stderr)
            err.write("comment-check: ast-grep could not scan\n")
            return 1
    counts = {}
    fails = []
    prefix = str(src) + os.sep
    for raw in p.stdout.splitlines():
        if not raw.strip():
            continue
        try:
            hit = json.loads(raw)
        except json.JSONDecodeError:
            continue
        file_name = hit.get("file", "")
        if file_name.startswith(prefix):
            rel = file_name[len(prefix) :]
        else:
            try:
                rel = Path(file_name).resolve().relative_to(src.resolve()).as_posix()
            except ValueError:
                rel = file_name
        rel = rel.replace(os.sep, "/")
        rule = hit.get("ruleId", "")
        message = hit.get("message", "")
        line_no = hit.get("range", {}).get("start", {}).get("line", 0) + 1
        if rule == "comment":
            counts[rel] = counts.get(rel, 0) + 1
        elif rule in ("test-env",):
            continue
        else:
            fails.append(f"{rel}:{line_no}: {message} ({rule})")
    if counts_only:
        for rel in sorted(counts):
            out.write(f"{rel} {counts[rel]}\n")
        return 0
    try:
        baseline_text = reader.read_text(".config/comment-baseline.txt")
    except FileNotFoundError:
        baseline_text = ""
    baseline = parse_comment_baseline(baseline_text)
    for rel in sorted(counts):
        allowed = baseline.get(rel, 0)
        if counts[rel] > allowed:
            fails.append(
                f"{rel}: {counts[rel]} comments, above its baseline of {allowed} (comment-check)"
            )
    if base:
        commit_reader = RepoReader(root, "commit", base)
        if commit_reader.exists(".config/comment-baseline.txt"):
            base_baseline = parse_comment_baseline(
                commit_reader.read_text(".config/comment-baseline.txt")
            )
            for path, value in baseline.items():
                if path in base_baseline:
                    if value > base_baseline[path]:
                        fails.append(
                            f"{path}: baseline {value}, above the base of "
                            f"{base_baseline[path]} (comment-check --base)"
                        )
                elif value > 0:
                    fails.append(
                        f"{path}: baseline {value}, above the base of 0 (comment-check --base); "
                        "new or renamed files start at 0"
                    )
    for rel in files:
        text = texts[rel]
        lines = text.split("\n")
        for lineno, line in enumerate(lines, 1):
            if "ast-grep-ignore" in line and not re.match(
                r"^\s*// ast-grep-ignore: [a-z-]+(, ?[a-z-]+)* -- \S", line
            ):
                fails.append(
                    f"{rel}:{lineno}: ast-grep-ignore must be its own // line with rules "
                    "and a reason after -- (bare-ignore)"
                )
        if not any(re.match(r"^\s*//!", line) for line in lines):
            continue
        if inner_doc_ok(rel, reader, fails):
            continue
        for lineno, line in enumerate(lines, 1):
            if re.match(r"^\s*//!", line):
                fails.append(
                    f"{rel}:{lineno}: //! doc on a private module; make it // or make "
                    "the module pub(crate) (inner-doc)"
                )
    if fails:
        for line in sorted(fails):
            err.write(f"{line}\n")
        return 1
    out.write(
        f"comment-check: {len(files)} product files, "
        f"{sum(counts.values())} comments, within the baseline\n"
    )
    return 0


def is_num(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9]+", value) is not None


def parse_size_budget(text):
    data = {
        "allow_expect": None,
        "vendor_ceiling": None,
        "crates": {},
        "max_impl": {},
        "legacy": False,
        "errors": [],
    }
    for raw in text.splitlines():
        if raw.startswith("#") or not raw.split():
            continue
        fields = raw.split()
        key = fields[0]
        if key == "target":
            data["legacy"] = True
            continue
        if key == "allow_expect" and len(fields) == 2:
            data["allow_expect"] = int(fields[1]) if is_num(fields[1]) else fields[1]
        elif key == "vendor_ceiling" and len(fields) == 2:
            data["vendor_ceiling"] = int(fields[1]) if is_num(fields[1]) else fields[1]
        elif (
            len(fields) == 2
            and key.startswith(("crates/", "vendor/"))
            and is_num(fields[1])
        ):
            data["legacy"] = True
        elif key == "crate" and len(fields) == 3:
            name, value = fields[1], fields[2]
            if not is_num(value):
                data["errors"].append(f"size-budget: bad ceiling for {name}: {raw}")
            elif name in data["crates"]:
                data["errors"].append(f"size-budget: duplicate crate ceiling for {name}")
            else:
                data["crates"][name] = int(value)
        elif key == "max_impl" and len(fields) == 3:
            name, value = fields[1], fields[2]
            if not is_num(value):
                data["errors"].append(f"size-budget: bad max_impl ceiling for {name}: {raw}")
            elif name in data["max_impl"]:
                data["errors"].append(f"size-budget: duplicate max_impl ceiling for {name}")
            else:
                data["max_impl"][name] = int(value)
        else:
            data["errors"].append(f"size-budget: bad line in .config/size-budget.txt: {raw}")
    return data


def impl_scatter(reader, files, texts=None):
    blocks = {}
    pattern = re.compile(
        r"(?m)^[ \t]*(?:pub(?:[ \t]*\([^)]*\))?[ \t]+)?(?:unsafe[ \t]+)?impl(?:<[^>{}]*>)?[ \t]+"
        r"(?:[A-Za-z_][\w:<>]*[ \t]+for[ \t]+)?([A-Za-z_]\w*)[ \t]*"
        r"(?:<[^>{}]*>)?[ \t]*(?:where[^{]*)?\{"
    )
    if texts is None:
        texts = reader.read_texts(files)
    for path in files:
        text = texts[path]
        masked = mask_rust(text)
        for match in pattern.finditer(masked):
            blocks.setdefault(match.group(1), set()).add(path)
    return {name: len(paths) for name, paths in blocks.items()}


def cmd_size_budget(root, out, err, base=None):
    if base and not is_commit(root, base):
        err.write(f"size-budget: base {base} is not a commit\n")
        return 1
    budget_rel = ".config/size-budget.txt"
    budget_path = root / budget_rel
    if not budget_path.is_file():
        err.write(f"size-budget: missing {budget_rel}\n")
        return 1
    reader = RepoReader(root, "tree")
    files = product_files(reader)
    counts = {}
    crates = {}
    total = 0
    texts = reader.read_texts(files)
    for path in files:
        text = texts[path]
        n = text.count("\n")
        counts[path] = n
        total += n
        crate = path.split("/")[1]
        crates[crate] = crates.get(crate, 0) + n
    vendor_total = 0
    for path in reader.walk_files("vendor", ".rs"):
        if is_product_file(path, "vendor"):
            vendor_total += reader.read_text(path).count("\n")
    marker_total = sum(
        1
        for path in files
        for line in texts[path].split("\n")
        if re.search(r"#!?\[(allow|expect)\(", line)
    )
    scatter = impl_scatter(reader, files, texts)
    micro = {}
    for path, n in counts.items():
        name = path.rsplit("/", 1)[-1]
        if n < 30 and name not in ("mod.rs", "lib.rs"):
            micro[path] = n
    config = parse_size_budget(budget_path.read_text(encoding="utf-8"))
    fails = list(config["errors"])
    allow_expect = config["allow_expect"]
    vendor_ceiling = config["vendor_ceiling"]
    if not isinstance(allow_expect, int):
        fails.append(f"size-budget: {budget_rel} needs an 'allow_expect <count>' ceiling")
    elif marker_total > allow_expect:
        fails.append(
            f"size-budget: product Rust has {marker_total} #[allow]/#[expect] markers, "
            f"above the ceiling of {allow_expect}"
        )
    if not isinstance(vendor_ceiling, int):
        fails.append(f"size-budget: {budget_rel} needs a 'vendor_ceiling <lines>' line")
    elif vendor_total > vendor_ceiling:
        fails.append(
            f"size-budget: vendor Rust is {vendor_total} lines, above the ceiling of {vendor_ceiling}"
        )
    crate_dirs = {path.split("/")[1] for path in files}
    for crate, ceiling in config["crates"].items():
        if crate not in crate_dirs:
            fails.append(f"size-budget: crate {crate} is listed but has no product Rust files; remove it")
        elif crates.get(crate, 0) > ceiling:
            fails.append(
                f"size-budget: crate {crate} is {crates[crate]} lines, above its ceiling of {ceiling}"
            )
    for crate in sorted(crate_dirs):
        if crate not in config["crates"]:
            fails.append(
                f"size-budget: crate {crate} has {crates[crate]} product lines and no crate ceiling; add 'crate {crate} {crates[crate]}'"
            )
    for name, ceiling in config["max_impl"].items():
        if scatter.get(name, 0) > ceiling:
            fails.append(
                f"size-budget: impl {name} spans {scatter[name]} files, above its ceiling of {ceiling}"
            )
    for name, count in sorted(scatter.items()):
        if count >= 2 and name not in config["max_impl"]:
            fails.append(
                f"size-budget: impl {name} spans {count} files and has no max_impl ceiling; add 'max_impl {name} {count}'"
            )

    base_total = None
    base_config = None
    base_files = set()
    base_scatter = {}
    cost_lines = []
    if base:
        commit_reader = RepoReader(root, "commit", base)
        base_files = set(product_files(commit_reader))
        base_texts = commit_reader.read_texts(sorted(base_files))
        base_total = sum(base_texts[path].count("\n") for path in base_files)
        if commit_reader.exists(budget_rel):
            base_config = parse_size_budget(commit_reader.read_text(budget_rel))
        base_scatter = impl_scatter(commit_reader, sorted(base_files), base_texts)
        base_crates = {}
        for path in base_files:
            base_crates[path.split("/")[1]] = (
                base_crates.get(path.split("/")[1], 0) + base_texts[path].count("\n")
            )
        if base_config:
            base_config["actual"] = base_crates
        for path, n in sorted(micro.items()):
            if path not in base_files:
                fails.append(
                    f"size-budget: new micro-file {path} is {n} lines (<30); fold it into an existing module"
                )
        if base_config and not base_config.get("legacy", False):
            for crate, ceiling in sorted(config["crates"].items()):
                if crate in base_config["crates"]:
                    base_ceiling = base_config["crates"][crate]
                    if ceiling > base_ceiling:
                        cost_lines.append(
                            f"Cost: {crate} prod Rust went from main's {base_config.get('actual', {}).get(crate, '?')} "
                            f"to {crates.get(crate, 0)}; ceiling raised from {base_ceiling} to {ceiling}."
                        )
                elif ceiling > 0:
                    cost_lines.append(
                        f"Cost: new crate {crate} starts at {ceiling} product lines."
                    )
            for name, ceiling in sorted(config["max_impl"].items()):
                if name in base_config["max_impl"]:
                    if ceiling > base_config["max_impl"][name]:
                        fails.append(
                            f"size-budget: max_impl {name} rose from {base_config['max_impl'][name]} to {ceiling}; re-cohere instead"
                        )
                elif ceiling > 0:
                    fails.append(
                        f"size-budget: new max_impl ceiling for {name} must start at 0"
                    )
            base_allow = base_config.get("allow_expect")
            if isinstance(base_allow, int) and isinstance(allow_expect, int) and allow_expect > base_allow:
                cost_lines.append(
                    f"Cost: allow_expect rose from main's {base_allow} to {allow_expect}."
                )
            base_vendor = base_config.get("vendor_ceiling")
            if isinstance(base_vendor, int) and isinstance(vendor_ceiling, int) and vendor_ceiling > base_vendor:
                cost_lines.append(
                    f"Cost: vendor_ceiling rose from main's {base_vendor} to {vendor_ceiling}."
                )

    if base is not None and base_total is not None and total > base_total:
        cost_lines.insert(
            0,
            f"Cost: product Rust went from main's {base_total} to {total} (+{total - base_total}).",
        )

    if fails:
        for line in sorted(fails):
            err.write(f"{line}\n")
        return 1
    if base is not None and base_total is not None:
        delta = total - base_total
        sign = "+" if delta >= 0 else ""
        out.write(f"size-budget: base {base_total}, now {total} ({sign}{delta})\n")
        for line in cost_lines:
            out.write(f"{line}\n")
    else:
        out.write(f"size-budget: {total} product lines\n")
    out.write(
        f"size-budget: {vendor_total} vendor lines, within the ceiling of "
        f"{vendor_ceiling} ({int(vendor_ceiling) - vendor_total} to spare)\n"
    )
    out.write(
        f"size-budget: {len(micro)} micro-files, {len(scatter)} impl types, "
        f"{marker_total} markers\n"
    )
    return 0


def cmd_crate_boundaries(root, out, err, metadata=None):
    gpui = frozenset({"gpui-fast", "kg-kit"})
    tokio_forbidden = frozenset(
        {
            "kg-domain",
            "kg-kit",
            "kg-phone",
            "kg-process",
            "kg-script",
            "kg-store",
            "kg-terminal",
            "kg-test-macro",
            "kg-ui",
            "kg-ui-shared",
            "kg-webview",
            "xtask",
        }
    )
    expected = {
        "kg": {"kg-client", "kg-core", "kg-domain", "kg-plugins", "kg-process", "kg-protocol", "kg-ui", "kg-kit"},
        "kg-client": {"kg-domain", "kg-protocol"},
        "kg-ui": {"kg-client", "kg-core", "kg-domain", "kg-kit", "kg-plugins", "kg-ui-shared", "kg-webview"},
        "kg-phone": {"kg-client", "kg-domain", "kg-kit", "kg-protocol", "kg-ui-shared"},
        "kg-ui-shared": {"kg-domain", "kg-kit"},
        "kg-plugins": {
            "kg-core",
            "kg-domain",
            "kg-process",
            "kg-script",
        },
        "kg-script": set(),
        "kg-protocol": {"kg-domain"},
        "kg-core": {"kg-domain", "kg-process", "kg-store", "kg-terminal"},
        "kg-store": {"kg-domain"},
        "kg-domain": set(),
        "kg-process": set(),
        "kg-terminal": {"kg-domain", "kg-process"},
        "kg-webview": set(),
        "kg-kit": set(),
        "kg-test-macro": set(),
        "xtask": set(),
    }
    expected_dev = {
        "kg": {"kg-core", "kg-plugins", "kg-ui"},
        "kg-client": set(),
        "kg-ui": {"kg-core", "kg-plugins", "kg-store", "kg-kit", "kg-ui-shared"},
        "kg-phone": set(),
        "kg-ui-shared": set(),
        "kg-plugins": {"kg-core", "kg-store"},
        "kg-script": set(),
        "kg-protocol": set(),
        "kg-core": {"kg-core", "kg-store", "kg-terminal", "kg-test-macro"},
        "kg-store": set(),
        "kg-domain": set(),
        "kg-process": set(),
        "kg-terminal": set(),
        "kg-webview": set(),
        "kg-kit": set(),
        "kg-test-macro": set(),
        "xtask": set(),
    }
    workspace = set(expected)
    if metadata is None:
        try:
            p = subprocess.run(
                ["cargo", "metadata", "--format-version", "1", "--locked"],
                cwd=root,
                capture_output=True,
                text=True,
            )
        except FileNotFoundError as exc:
            err.write(f"crate-boundaries: {exc}\n")
            return 1
        if p.returncode != 0:
            if p.stderr:
                err.write(p.stderr)
            err.write("crate-boundaries: cargo metadata failed\n")
            return 1
        try:
            meta = json.loads(p.stdout)
        except json.JSONDecodeError as exc:
            err.write(f"crate-boundaries: invalid cargo metadata: {exc}\n")
            return 1
    else:
        meta = metadata
    packages = meta.get("packages", [])
    by_name = {}
    id_to_name = {}
    for pkg in packages:
        by_name[pkg["name"]] = pkg
        id_to_name[pkg["id"]] = pkg["name"]
    resolve = meta.get("resolve") or {}
    nodes = {node["id"]: node for node in resolve.get("nodes", [])}

    def dep_names(pkg_name, kinds):
        pkg = by_name[pkg_name]
        result = set()
        for dep in pkg.get("dependencies", []):
            if dep.get("kind") not in kinds:
                continue
            dep_name = dep["name"]
            if dep_name in workspace:
                result.add(dep_name)
        return result

    def normal_dep_names(pkg_name):
        return dep_names(pkg_name, (None, "normal"))

    def dev_dep_names(pkg_name):
        return dep_names(pkg_name, ("dev",))

    def gpui_reachable(from_name, kinds=(None, "normal"), skip_edges=frozenset()):
        start = by_name[from_name]["id"]
        seen = set()
        stack = [(start, from_name)]
        hit = []
        while stack:
            pid, current = stack.pop()
            if pid in seen:
                continue
            seen.add(pid)
            name = id_to_name.get(pid, "")
            if name in gpui:
                hit.append(name)
                continue
            node = nodes.get(pid)
            if not node:
                continue
            for dep in node.get("deps", []):
                dep_kinds = dep.get("dep_kinds") or [{"kind": None}]
                if not any(kind.get("kind") in kinds for kind in dep_kinds):
                    continue
                dep_name = id_to_name.get(dep["pkg"], "")
                if (current, dep_name) in skip_edges:
                    continue
                stack.append((dep["pkg"], dep_name))
        return sorted(set(hit))

    errors = []
    gpui_core = gpui_reachable("kg-core", (None, "normal", "dev"))
    if gpui_core:
        errors.append(
            "kg-core must not depend on GPUI crates, including dev-dependencies; reachable: "
            + ", ".join(gpui_core)
        )
    if "kg-domain" not in by_name:
        errors.append("missing kg-domain package in cargo metadata")
    else:
        gpui_hits = gpui_reachable("kg-domain", (None, "normal", "dev"))
        if gpui_hits:
            errors.append(
                "kg-domain must not depend on GPUI crates through normal or dev dependencies; reachable: "
                + ", ".join(gpui_hits)
            )
    if "kg-plugins" not in by_name:
        errors.append("missing kg-plugins package in cargo metadata")
    else:
        gpui_hits = gpui_reachable("kg-plugins")
        if gpui_hits:
            errors.append(
                "kg-plugins must not depend on GPUI crates through normal dependencies; reachable: "
                + ", ".join(gpui_hits)
            )
    if "kg-domain" in by_name:
        direct_clap = any(
            dep.get("name") == "clap"
            for dep in by_name["kg-domain"].get("dependencies", [])
        )

        def reaches_package(name, target):
            start = by_name[name]["id"]
            stack = [(start, True)]
            seen = set()
            while stack:
                pid, root = stack.pop()
                if pid in seen:
                    continue
                seen.add(pid)
                if id_to_name.get(pid) == target:
                    return True
                node = nodes.get(pid)
                if not node:
                    continue
                for dep in node.get("deps", []):
                    kinds = dep.get("dep_kinds") or [{"kind": None}]
                    allowed = any(
                        edge.get("kind") in (None, "normal", "build")
                        or (root and edge.get("kind") == "dev")
                        for edge in kinds
                    )
                    if allowed:
                        stack.append((dep["pkg"], False))
            return False

        if direct_clap or reaches_package("kg-domain", "clap"):
            errors.append(
                "kg-domain must not depend on clap through normal, dev or build dependencies"
            )
        domain_src = root / "crates" / "domain" / "src"
        if domain_src.is_dir():
            for path in sorted(domain_src.rglob("*.rs")):
                text = path.read_text(encoding="utf-8")
                rel = path.relative_to(root).as_posix()
                if "std::fs" in text:
                    errors.append(
                        f"{rel} uses std::fs; kg-domain owns no filesystem access"
                    )
                if any(
                    re.search(r"\bclap\b", line.split("//", 1)[0])
                    for line in text.splitlines()
                ):
                    errors.append(f"{rel} mentions clap in code; the CLI AST lives in crates/kg")
    for pkg in packages:
        name = pkg["name"]
        if name not in workspace:
            continue
        for dep in pkg.get("dependencies", []):
            dep_name = dep["name"]
            if dep_name == "rusqlite" and name not in {"kg-plugins", "kg-store"}:
                errors.append(
                    f"only kg-store and kg-plugins may depend on {dep_name}; {name} does too"
                )
            if dep_name == "tokio" and name in tokio_forbidden:
                errors.append(
                    f"{name} must not depend on tokio (see docs/architecture.md); "
                    "Runtime::Tokio lives in kg-core, kg-plugins, kg-client, kg-protocol and kg"
                )
            if dep.get("kind") not in (None, "normal"):
                continue
            if dep_name == "kg-store" and name != "kg-core":
                errors.append(f"only kg-core may depend on {dep_name}; {name} does too")
            if dep_name == "anyhow" and name not in {"kg", "kg-kit"}:
                errors.append(
                    f"only kg and kg-kit may depend on {dep_name}; {name} does too"
                )
    for crate, want in sorted(expected.items()):
        if crate not in by_name:
            errors.append(f"missing {crate} package in cargo metadata")
            continue
        have = normal_dep_names(crate)
        if have != want:
            extra = sorted(have - want)
            missing = sorted(want - have)
            parts = [f"crate graph mismatch for {crate}"]
            if extra:
                parts.append(f"unexpected edges: {', '.join(extra)}")
            if missing:
                parts.append(f"missing edges: {', '.join(missing)}")
            errors.append("; ".join(parts))
        dev_have = dev_dep_names(crate)
        dev_want = expected_dev.get(crate, set())
        if dev_have != dev_want:
            extra = sorted(dev_have - dev_want)
            missing = sorted(dev_want - dev_have)
            parts = [f"dev-dependency graph mismatch for {crate}"]
            if extra:
                parts.append(f"unexpected edges: {', '.join(extra)}")
            if missing:
                parts.append(f"missing edges: {', '.join(missing)}")
            errors.append("; ".join(parts))
    for crate in (
        "kg-domain",
        "kg-store",
        "kg-core",
        "kg-protocol",
        "kg-client",
        "kg-phone",
        "kg-ui-shared",
        "kg-test-macro",
    ):
        path = root / "crates" / crate.removeprefix("kg-") / "src" / "lib.rs"
        text = path.read_text(encoding="utf-8") if path.is_file() else ""
        if not re.search(r"(?m)^#!\[forbid\(unsafe_code\)\]", text):
            errors.append(f"{crate} must declare #![forbid(unsafe_code)] in src/lib.rs")
    ui = by_name.get("kg-ui")
    if ui is not None:
        features = ui.get("features", {})
        if features.get("default") != ["desktop"]:
            errors.append("kg-ui default features must be [desktop]")
        desktop = set(features.get("desktop", []))
        for dep in ("kg-plugins", "kg-webview"):
            if f"dep:{dep}" not in desktop:
                errors.append(f"kg-ui desktop feature must enable dep:{dep}")
        if "kg-ui-shared/desktop" not in desktop:
            errors.append("kg-ui desktop feature must enable kg-ui-shared/desktop")
        for dep in ui.get("dependencies", []):
            if dep.get("kind") not in (None, "normal"):
                continue
            if dep.get("name") in ("kg-plugins", "kg-webview") and not dep.get("optional"):
                errors.append(f"kg-ui {dep['name']} dependency must be optional behind desktop")
    architecture = root / "docs" / "architecture.md"
    diagram = {}
    if architecture.is_file():
        in_block = False
        for raw in architecture.read_text(encoding="utf-8").splitlines():
            if raw.startswith("```"):
                in_block = not in_block
                continue
            if not in_block:
                continue
            match = re.match(r"^([a-z][a-z-]*)\s*──►\s*(.*)$", raw.strip())
            if not match:
                continue
            crate = match.group(1)
            deps = {
                part.strip()
                for part in match.group(2).split(",")
                if part.strip()
            }
            diagram[crate] = deps
    if not diagram:
        errors.append(
            "docs/architecture.md has no crate diagram (lines like 'kg-core ──► kg-domain')"
        )
    elif diagram != expected:
        for crate in sorted(set(diagram) | set(expected)):
            if crate not in diagram:
                errors.append(f"docs/architecture.md crate diagram is missing {crate}")
            elif crate not in expected:
                errors.append(f"docs/architecture.md crate diagram has unexpected crate {crate}")
            elif diagram[crate] != expected[crate]:
                errors.append(
                    f"docs/architecture.md crate diagram for {crate} does not match crate-boundaries EXPECTED"
                )
    manifests = sorted((root / "crates").glob("*/Cargo.toml"))
    xtask_manifest = root / "xtask" / "Cargo.toml"
    if xtask_manifest.is_file():
        manifests.append(xtask_manifest)
    else:
        errors.append("missing xtask/Cargo.toml")
    for manifest in manifests:
        rel = manifest.relative_to(root).as_posix()
        try:
            data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as exc:
            errors.append(f"{rel} is not valid TOML: {exc}")
            continue
        lints = data.get("lints")
        if not (isinstance(lints, dict) and lints.get("workspace") is True):
            errors.append(f"{rel} must declare [lints] workspace = true")
        package = data.get("package")
        for field in ("edition", "license"):
            value = package.get(field) if isinstance(package, dict) else None
            if not (isinstance(value, dict) and value.get("workspace") is True):
                errors.append(f"{rel} must inherit workspace {field}")
    if errors:
        for line in errors:
            err.write(f"crate-boundaries: {line}\n")
        return 1
    out.write(
        "crate-boundaries: workspace graph, dev-dependencies and architecture diagram match this script\n"
    )
    return 0


def cmd_notices(root, out, err):
    reader = RepoReader(root, "tree")
    try:
        lock = reader.read_bytes("Cargo.lock")
        notices = reader.read_text("assets/THIRD-PARTY-NOTICES.txt")
    except FileNotFoundError as exc:
        err.write(f"notices-check: missing {exc}\n")
        return 1
    digest = hashlib.sha256(lock).hexdigest()
    if f"cargo-lock {digest}" not in notices.splitlines():
        err.write(
            "notices-check: assets/THIRD-PARTY-NOTICES.txt was made from another "
            "Cargo.lock; run sh scripts/third-party-notices.sh\n"
        )
        return 1
    out.write("notices-check: the notices match Cargo.lock\n")
    return 0


HEX = re.compile(r"#([0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3})\b")
CTOR = re.compile(r"(?<!\.)\b(?:rgb|rgba|hsl|hsla)\s*\(")
INT = re.compile(
    r"\b0x[0-9a-fA-F](?:_?[0-9a-fA-F]){5}(?:(?:_?[0-9a-fA-F]){2})?"
    r"(?:_?(?:[ui](?:8|16|32|64|128|size)))?\b",
    re.IGNORECASE,
)
SETTERS = (
    "gap|p|px|py|pl|pr|pt|pb|w|h|size|min_w|min_h|max_w|max_h|"
    "top|bottom|left|right|inset|m|mx|my|mt|mb|ml|mr"
)
VIEW_RULES = {
    "px": re.compile(r"(?<![A-Za-z_])px\(\s*(?!0(?:\.0*)?\s*\))[0-9]+(?:\.[0-9]*)?\s*\)"),
    "shorthand": re.compile(r"\.(?:" + SETTERS + r")_(?:[1-9][0-9]*|0p5)\(\)"),
    "rems": re.compile(r"(?<![A-Za-z_])rems\(\s*[0-9]"),
    "const": re.compile(
        r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?const\s+[A-Z][A-Z0-9_]*\s*:\s*"
        r"(?:f32|f64|gpui::Rems|Rems|Pixels)\s*="
    ),
    "button": re.compile(r"(?<![A-Za-z_])Button::new"),
    "border": re.compile(r"\.border(?:_[tblrxy])?_[2-9]\(\)"),
    "rounded": re.compile(r"\.rounded\(\s*px\(\s*[0-9]"),
}
OPACITY = re.compile(r"\.opacity\(")
NUMBER = re.compile(r"(?<![A-Za-z_0-9.])[0-9]+(?:\.[0-9]*)?")
CFG_TEST = re.compile(
    r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{"
)


def view_product_rs(directory):
    if not directory.is_dir():
        return
    for path in sorted(directory.rglob("*.rs")):
        name = path.name
        if name == "tests.rs" or name.endswith("_test.rs"):
            continue
        if "tests" in path.parts:
            continue
        yield path


def strip_test_modules(text):
    out = []
    index = 0
    for match in CFG_TEST.finditer(text):
        if match.start() < index:
            continue
        out.append(text[index : match.start()])
        depth = 0
        at = match.end() - 1
        while at < len(text):
            char = text[at]
            if char == "{":
                depth += 1
            elif char == "}":
                depth -= 1
                if depth == 0:
                    break
            at += 1
        index = at + 1
    out.append(text[index:])
    return "".join(out)


def opacity_hits(text):
    hits = 0
    for match in OPACITY.finditer(text):
        depth = 1
        at = match.end()
        while at < len(text) and depth:
            if text[at] == "(":
                depth += 1
            elif text[at] == ")":
                depth -= 1
            at += 1
        argument = text[match.end() : at - 1].strip()
        if any(float(n) != 0.0 for n in NUMBER.findall(argument)):
            hits += 1
    return hits


def read_design_baseline_path_text(text):
    counts = {}
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        path_part, _, value = line.rpartition(":")
        head, _, rule = path_part.strip().rpartition(" ")
        counts[(head, rule)] = int(value.strip())
    return counts


def read_design_baseline(path):
    if not path.is_file():
        return {}
    return read_design_baseline_path_text(path.read_text(encoding="utf-8"))


def cmd_view_colors(root, out, err, arg_root=".", write_baseline=False, base=None):
    if base and not is_commit(root, base):
        err.write(f"view-colors: base {base} is not a commit\n")
        return 1
    scan_root = Path(arg_root)
    if not scan_root.is_absolute():
        scan_root = root / scan_root
    baseline_path = root / ".config" / "design-baseline.txt"
    errors = []
    counts = {}
    for crate in ("ui", "ui-shared"):
        ui = scan_root / "crates" / crate / "src"
        for path in view_product_rs(ui):
            rel = path.relative_to(scan_root).as_posix()
            if rel.startswith(
                (
                    f"crates/{crate}/src/design/",
                    f"crates/{crate}/src/theme/",
                )
            ):
                continue
            text = path.read_text(encoding="utf-8")
            for i, line in enumerate(text.splitlines(), 1):
                if HEX.search(line) or CTOR.search(line) or INT.search(line):
                    errors.append(
                        f"view-colors: {rel}:{i}: color literal in a view. "
                        "Colors come from the Workbench theme tokens (docs/look.md), "
                        "never literals in views.\n"
                        f"    {line.strip()}"
                    )
            body = strip_test_modules(text)
            file_counts = {rule: len(pattern.findall(body)) for rule, pattern in VIEW_RULES.items()}
            file_counts["opacity"] = opacity_hits(body)
            for rule, count in file_counts.items():
                if count:
                    counts[(rel, rule)] = count
    if write_baseline:
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        lines = [
            "# Layout literals per view file and rule, a count that may only go down.",
            "# Format: <file> <rule>: <count>. Rules: px, shorthand, rems, const, button,",
            "# opacity, border, rounded. Regenerate after a migration lowers a file:",
            "#   python3 -I scripts/check.py view-colors --baseline",
            "",
        ]
        for rel, rule in sorted(counts):
            lines.append(f"{rel} {rule}: {counts[(rel, rule)]}")
        baseline_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        out.write(
            "view-colors: wrote .config/design-baseline.txt with "
            f"{len(counts)} file-rule lines in "
            f"{len({rel for rel, _ in counts})} view files\n"
        )
        return 0
    baseline = read_design_baseline(baseline_path) if arg_root == "." else {}
    for (rel, rule), count in sorted(counts.items()):
        allowed = baseline.get((rel, rule), 0)
        if count > allowed:
            errors.append(
                f"view-colors: {rel} {rule}: {count}, baseline {allowed}. "
                "Use crate::design: a button kind, a token, a fixed size, a design::alpha name or a "
                "size named in design/geometry."
            )
        elif count < allowed:
            out.write(f"lower the baseline for {rel} {rule}: {allowed} -> {count}\n")
    for rel, rule in sorted(baseline):
        if (rel, rule) not in counts:
            out.write(
                f"lower the baseline for {rel} {rule}: {baseline[(rel, rule)]} -> 0\n"
            )
    if base:
        commit_reader = RepoReader(root, "commit", base)
        if commit_reader.exists(".config/design-baseline.txt"):
            base_baseline = read_design_baseline_path_text(
                commit_reader.read_text(".config/design-baseline.txt")
            )
            for key, value in sorted(baseline.items()):
                rel, rule = key
                if key in base_baseline:
                    if value > base_baseline[key]:
                        errors.append(
                            f"view-colors: baseline raised for {rel} {rule} from "
                            f"{base_baseline[key]} to {value}; the baseline may only go down"
                        )
                elif value > 0:
                    errors.append(
                        f"view-colors: baseline {value} for new/renamed {rel} {rule} "
                        "must start at 0"
                    )
    if errors:
        err.write("\n".join(errors) + "\n")
        return 1
    out.write("view-colors: views use theme tokens\n")
    return 0


def cmd_behaviour(root, out, err, paths_text, title, body):
    code = False
    doc = False
    for path in paths_text.splitlines():
        if path == "docs/behaviour.md":
            doc = True
        elif (
            path.startswith(("crates/core/src/", "crates/domain/src/", "crates/store/src/"))
            and path.endswith(".rs")
            and "tests" not in path.split("/")
            and path.rsplit("/", 1)[-1] not in ("tests.rs", "test_support.rs")
            and not path.endswith("_test.rs")
        ):
            code = True
    if not code or doc:
        return 0
    reason = None
    for line in body.splitlines():
        match = re.match(r"^\s*Behaviour:\s*unchanged,\s*(.*?)\s*$", line)
        if match:
            if len(match.group(1)) >= 10:
                return 0
            reason = match.group(1)
    if reason is not None:
        err.write(
            "behaviour-check: the line 'Behaviour: unchanged, <why>' needs a real reason "
            "of at least 10 characters.\n"
        )
        return 1
    err.write(
        "behaviour-check: this PR changes kg-core, kg-domain or kg-store code but not "
        "docs/behaviour.md.\n"
    )
    err.write(
        "behaviour-check: say the new behaviour there, or add a body line "
        "'Behaviour: unchanged, <why>' with a real reason.\n"
    )
    return 1


RUST_IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
RUST_ENUM = re.compile(r"\bpub\s+enum\s+([A-Za-z_][A-Za-z0-9_]*)\b[^{;]*\{")
PREF_KEY = re.compile(
    r"\bpub\s+const\s+([A-Z][A-Z0-9_]*)\s*:\s*&\s*str\s*=\s*\"([^\"]*)\"\s*;"
)
BEHAVIOUR_H2 = re.compile(r"^##\s+(.+?)\s*$")
BEHAVIOUR_H3 = re.compile(r"^###\s+(.+?)\s*$")


def enum_variants_in_body(body):
    variants = []
    i = 0
    n = len(body)
    while i < n:
        char = body[i]
        if char.isspace() or char in ",;":
            i += 1
            continue
        if char == "#":
            j = i + 1
            while j < n and body[j] in "! \t\r\n":
                j += 1
            if j < n and body[j] == "[":
                depth = 0
                while j < n:
                    if body[j] == "[":
                        depth += 1
                    elif body[j] == "]":
                        depth -= 1
                        if depth == 0:
                            j += 1
                            break
                    j += 1
                i = j
                continue
        match = RUST_IDENT.match(body, i)
        if not match:
            i += 1
            continue
        variants.append(match.group(0))
        i = match.end()
        depth = 0
        while i < n:
            ch = body[i]
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth = max(0, depth - 1)
            elif ch in ",;" and depth == 0:
                i += 1
                break
            i += 1
    return variants


def rust_op_variants(text):
    code = mask_rust(strip_test_items(text))
    result = {}
    for match in RUST_ENUM.finditer(code):
        name = match.group(1)
        if not name.endswith("Op"):
            continue
        start = match.end() - 1
        depth = 0
        end = start
        while end < len(code):
            if code[end] == "{":
                depth += 1
            elif code[end] == "}":
                depth -= 1
                if depth == 0:
                    break
            end += 1
        if end >= len(code):
            continue
        result.setdefault(name, set()).update(
            enum_variants_in_body(code[start + 1 : end])
        )
    return result


def op_variants(reader, directory):
    variants = {}
    for path in reader.walk_files(directory, ".rs"):
        if not is_product_file(path, "crates"):
            continue
        try:
            text = reader.read_text(path)
        except FileNotFoundError:
            continue
        for enum_name, names in rust_op_variants(text).items():
            for name in names:
                variants[(enum_name, name)] = path
    return variants


def diff_variant_removals(previous, current, label):
    removed = set(previous) - set(current)
    return [
        f"{label} {enum_name}.{variant} was removed from {previous[(enum_name, variant)]}"
        for enum_name, variant in sorted(removed)
    ]


def preference_keys(reader, path):
    if not reader.exists(path):
        return {}
    text = mask_rust(strip_test_items(reader.read_text(path)), keep_strings=True)
    keys = {}
    for match in PREF_KEY.finditer(text):
        value = match.group(2)
        if re.fullmatch(r"[a-z][a-z0-9-]*", value):
            keys[value] = (match.group(1), path)
    return keys


def behaviour_headings(reader, path):
    if not reader.exists(path):
        return {}
    headings = {}
    section = ""
    for line in reader.read_text(path).splitlines():
        match = BEHAVIOUR_H2.match(line)
        if match:
            section = match.group(1).strip()
            headings[("", section)] = line.strip()
            continue
        match = BEHAVIOUR_H3.match(line)
        if match:
            headings[(section, match.group(1).strip())] = line.strip()
    return headings


def removed_ux_items(root, base):
    current = RepoReader(root, "tree")
    previous = RepoReader(root, "commit", base)
    items = []
    items.extend(
        diff_variant_removals(
            op_variants(previous, "crates/domain/src"),
            op_variants(current, "crates/domain/src"),
            "Op variant",
        )
    )
    items.extend(
        diff_variant_removals(
            op_variants(previous, "crates/kg/src/cli/op"),
            op_variants(current, "crates/kg/src/cli/op"),
            "CLI command variant",
        )
    )
    prefs_path = "crates/domain/src/prefs.rs"
    old_prefs = preference_keys(previous, prefs_path)
    new_prefs = preference_keys(current, prefs_path)
    for key in sorted(set(old_prefs) - set(new_prefs)):
        name, path = old_prefs[key]
        items.append(f"preference key {key!r} was removed from {path} (was {name})")
    headings_path = "docs/behaviour.md"
    old_headings = behaviour_headings(previous, headings_path)
    new_headings = behaviour_headings(current, headings_path)
    for section, heading in sorted(set(old_headings) - set(new_headings)):
        if section:
            items.append(
                f"heading {heading!r} under section {section!r} was removed from {headings_path}"
            )
        else:
            items.append(f"heading {heading!r} was removed from {headings_path}")
    return items


def merge_base_with_head(root, ref):
    if not is_commit(root, ref):
        return None
    merged = git(root, ["merge-base", ref, "HEAD"])
    resolved = merged.stdout.strip() if merged.returncode == 0 else ""
    if not resolved or not is_commit(root, resolved):
        return None
    return resolved


def removed_ux_base(root, ref):
    return merge_base_with_head(root, ref)


def cmd_removed_ux(root, out, err, base=None):
    if base is None:
        base, rc = resolve_base(root, None, "removed-ux", err)
        if rc:
            return 2
    elif not is_commit(root, base):
        err.write(f"removed-ux: base {base} is not a commit\n")
        return 2
    resolved = removed_ux_base(root, base)
    if resolved is None:
        err.write(f"removed-ux: base {base} has no merge-base with HEAD\n")
        return 2
    items = removed_ux_items(root, resolved)
    if not items:
        err.write(
            "removed-ux: no removed Op variants, CLI commands, preference keys, "
            "or behaviour headings\n"
        )
        return 0
    for item in items:
        out.write(f"removed-ux: {item}\n")
    return 1


def embedded_image_urls(body):
    text = re.sub(r"```.*?```", "", body, flags=re.S)
    text = re.sub(r"`[^`\n]*`", "", text)
    urls = []
    for match in re.finditer(r"!\[[^\]]*\]\(\s*([^)\s]+)(?:\s+[^)]*)?\)", text, re.I):
        urls.append(match.group(1))
    for match in re.finditer(
        r"""<img\b[^>]*?(?<![\w-])src\s*=\s*["']?([^"'\s>]+)""", text, re.I
    ):
        urls.append(match.group(1))
    return urls


def is_github_attachment_url(url):
    try:
        parsed = urlparse(url)
    except ValueError:
        return False
    if parsed.scheme.lower() != "https" or not parsed.hostname:
        return False
    host = parsed.hostname.lower()
    if host == "github.com":
        return parsed.path.startswith("/user-attachments/")
    return host in {
        "user-images.githubusercontent.com",
        "private-user-images.githubusercontent.com",
        "objects.githubusercontent.com",
    }


def screenshot_key(url):
    try:
        parsed = urlparse(url)
    except ValueError:
        return url.split("#", 1)[0].split("?", 1)[0]
    if not parsed.scheme and not parsed.netloc:
        return url.split("#", 1)[0].split("?", 1)[0]
    host = (parsed.hostname or "").lower()
    if ":" in host and not host.startswith("["):
        host = f"[{host}]"
    try:
        port = parsed.port
    except ValueError:
        port = None
    netloc = host + (f":{port}" if port is not None else "")
    return parsed._replace(
        scheme=parsed.scheme.lower(), netloc=netloc, query="", fragment=""
    ).geturl()


def has_embedded_screenshot(body):
    return any(is_github_attachment_url(url) for url in embedded_image_urls(body))


def screenshot_in_git_log(root, url):
    key = screenshot_key(url)
    messages = git(root, ["log", "--all", "--format=%B"])
    if messages.returncode == 0 and key in messages.stdout:
        return True
    diff = git(root, ["log", "--all", "-S", key, "--format=%H", "-n", "1"])
    return diff.returncode == 0 and bool(diff.stdout.strip())


def body_prose(body):
    text = re.sub(r"<img\b[^>]*>", "", body, flags=re.I)
    return re.sub(r"!\[[^\]]*\]\([^)]*\)", "", text)


def section_text(body, title):
    lines = body.splitlines()
    start = None
    for index, line in enumerate(lines):
        if re.match(rf"^##\s+{re.escape(title)}\s*$", line.strip(), re.I):
            start = index + 1
            break
    if start is None:
        return ""
    collected = []
    for line in lines[start:]:
        if re.match(r"^##\s+", line.strip()):
            break
        collected.append(line)
    return "\n".join(collected)


LOCAL_SKIP_EXCUSE = re.compile(
    r"\b(unavailable|metal|locally|skipped|no mac|cannot run|workaround)\b", re.I
)


def local_pr_body_env(root, env, base, err):
    if all(key in env for key in ("SIZE_COST", "UI_CHANGED", "REMOVED_UX")):
        return env, True
    resolved = merge_base_with_head(root, base)
    if resolved is None:
        err.write(f"pr-body-check: base {base} has no merge-base with HEAD\n")
        return env, False
    local = dict(env)
    if "SIZE_COST" not in local:
        out = io.StringIO()
        problems = io.StringIO()
        if cmd_size_budget(root, out, problems, resolved) != 0:
            err.write(problems.getvalue())
            err.write("pr-body-check: size-budget failed while computing SIZE_COST\n")
            return local, False
        local["SIZE_COST"] = "\n".join(
            line for line in out.getvalue().splitlines() if line.startswith("Cost:")
        )
    if "UI_CHANGED" not in local:
        diff = git(root, ["diff", "--name-only", "--diff-filter=d", resolved, "HEAD"])
        if diff.returncode != 0:
            err.write(f"pr-body-check: cannot diff {resolved}..HEAD\n")
            return local, False
        local["UI_CHANGED"] = (
            "1"
            if any(is_user_facing_ui(path) for path in diff.stdout.splitlines() if path)
            else ""
        )
    if "REMOVED_UX" not in local:
        local["REMOVED_UX"] = "\n".join(
            f"removed-ux: {item}" for item in removed_ux_items(root, resolved)
        )
    return local, True


def cmd_pr_body(root, out, err, body_text, env, base=None):
    if base is not None:
        env, ok = local_pr_body_env(root, env, base, err)
        if not ok:
            return 1
    body = re.sub(r"<!--.*?-->", "", body_text, flags=re.S)
    lines = [line.strip() for line in body.splitlines() if line.strip()]
    errors = []
    sections = ["## What", "## Why", "## How", "## Notes", "## Test plan"]
    heads = [line for line in lines if re.match(r"#+ ", line)]
    unknown = [h for h in heads if h not in sections]
    if unknown:
        errors.append(
            "unknown heading: "
            + ", ".join(unknown)
            + " (use only What, Why, How, Notes, Test plan)"
        )
    order = [sections.index(h) for h in heads if h in sections]
    if heads[:2] != sections[:2]:
        errors.append("the first two headings must be ## What, then ## Why")
    elif order != sorted(set(order)):
        errors.append(
            "headings are out of order; the order is What, Why, How, Notes, Test plan"
        )
    closes = [
        i
        for i, line in enumerate(lines)
        if re.match(r"Closes\s+(?:[\w.-]+/[\w.-]+)?#\d+", line, re.I)
    ]
    if closes and closes[0] != 0:
        errors.append("the Closes line must be the first line of the body")
    size = len(body_prose(body).strip())
    if size > 1200:
        errors.append(
            f"the body is {size} characters outside comments; the limit is 1200"
        )
    want = env.get("SIZE_COST", "")
    for line in (raw.strip() for raw in want.splitlines()):
        if line and line not in body:
            errors.append(f"the body needs the line: {line}")
    what_text = section_text(body, "What")
    if re.search(r"(?im)^\s*Screens\s*:", what_text):
        errors.append(
            "keep Screens: lines in ## Notes or ## Test plan, not ## What: "
            "release-notes.py extracts ## What into GitHub releases"
        )
    if embedded_image_urls(what_text):
        errors.append(
            "keep screenshots in ## Notes or ## Test plan, not ## What: "
            "release-notes.py extracts ## What into GitHub releases"
        )
    seen_urls = {}
    for url in embedded_image_urls(body):
        key = screenshot_key(url)
        if key in seen_urls:
            errors.append(
                f"duplicate screenshot URL in the PR body: {url}; attach each capture once"
            )
        else:
            seen_urls[key] = url
    removed_ux = env.get("REMOVED_UX", "").strip()
    if removed_ux:
        reasons = []
        for line in lines:
            match = re.match(r"^Removed-UX:\s*(.*?)\s*$", line, re.I)
            if match:
                reasons.append(match.group(1))
        if not reasons:
            errors.append(
                "this PR removes user-facing surface ("
                + "; ".join(removed_ux.splitlines())
                + "); add a body line 'Removed-UX: <what was removed and its replacement or reason>'"
            )
        elif not any(len(reason) >= 10 for reason in reasons):
            errors.append(
                "the line 'Removed-UX: <what was removed and its replacement or reason>' "
                "needs at least 10 characters after the colon"
            )
    scene_dir = root / "scripts" / "smoke-scenes"
    scenes = (
        {p.stem for p in scene_dir.glob("*.sh")} - {"common"}
        if scene_dir.is_dir()
        else set()
    )
    if env.get("UI_CHANGED") == "1":
        screens = next((line for line in lines if re.match(r"^Screens:", line)), "")
        none_reason = None
        none_ok = False
        if screens:
            none_match = re.match(r"^Screens:\s*none\s*(?:,(.*))?$", screens, re.I)
            if none_match:
                none_reason = (none_match.group(1) or "").strip()
        if none_reason is not None:
            if len(none_reason) < 15:
                errors.append(
                    "Screens: none needs a real reason after a comma of at least 15 characters"
                )
            elif LOCAL_SKIP_EXCUSE.search(none_reason):
                errors.append(
                    "Screens: none refuses a missing-toolchain or local-skip excuse "
                    f"({none_reason!r}); a visual UI PR needs a real capture, not a "
                    "local-environment skip excuse"
                )
            else:
                none_ok = True
        elif not re.match(r"^Screens:\s*\S", screens):
            errors.append(
                'a user-facing UI change needs a "Screens: <scene>" line from sh scripts/smoke.sh --scene'
            )
        else:
            rest = screens.split(":", 1)[1].strip()
            rest = re.sub(r"\([^)]*\)\s*$", "", rest).strip()
            names = [part for part in re.split(r"[\s,]+", rest) if part]
            if not names:
                errors.append('the Screens line needs a scene name from scripts/smoke-scenes/*.sh')
            for name in names:
                if name not in scenes:
                    errors.append(
                        f"Screens names unknown scene {name!r}; use one of: "
                        + ", ".join(sorted(scenes))
                    )
            if re.search(r"\b(browser|chat)\b", rest) and "skipped" not in screens.lower():
                errors.append(
                    "browser and chat page pixels are skipped offscreen; say "
                    '"skipped" on the Screens line so a skipped proof is not counted as proven'
                )
        if not none_ok:
            urls = embedded_image_urls(body)
            valid_urls = [url for url in urls if is_github_attachment_url(url)]
            if not urls or not valid_urls:
                errors.append(
                    "a user-facing UI change needs an embedded screenshot in the PR body: "
                    "add ![after](https://github.com/user-attachments/assets/...) or "
                    '<img src="https://github.com/user-attachments/assets/..."> '
                    "(GitHub attachment hosts only; local paths do not render on GitHub)"
                )
            for url in valid_urls:
                if screenshot_in_git_log(root, screenshot_key(url)):
                    errors.append(
                        f"screenshot URL already appears in git log: {url}; attach a fresh capture"
                    )
    if errors:
        for error in errors:
            err.write(f"pr-body-check: {error}\n")
        return 1
    out.write("pr-body-check: the body follows the template shape\n")
    return 0


def run_jscpd(root, out, err, write_baseline, command, env, base=None):
    baseline_path = root / ".config" / "jscpd-baseline.txt"
    baseline_rel = ".config/jscpd-baseline.txt"
    if base and not is_commit(root, base):
        err.write(f"jscpd-check: base {base} is not a commit\n")
        return 1
    if not baseline_path.is_file() and not write_baseline:
        err.write(f"jscpd-check: missing {baseline_rel}\n")
        return 1
    with tempfile.TemporaryDirectory(prefix="check-jscpd-") as tmp:
        tmp_path = Path(tmp)
        cmd = [
            *command,
            "--config",
            ".config/jscpd.json",
            "--reporters",
            "json",
            "--output",
            str(tmp_path),
        ]
        if base:
            cmd.extend(["--baseline-from-ref", base, "--fail-on-new-clones"])
        try:
            p = subprocess.run(
                cmd,
                cwd=root,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                env=env,
            )
        except FileNotFoundError as exc:
            err.write(f"jscpd-check: {exc}\n")
            return 1
        if p.returncode != 0:
            if p.stdout:
                err.write(p.stdout)
            err.write("jscpd-check: jscpd failed\n")
            return 1
        try:
            report = json.loads((tmp_path / "jscpd-report.json").read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            err.write(f"jscpd-check: cannot read report: {exc}\n")
            return 1
    total = report["statistics"]["total"]
    clones = int(total["clones"])
    lines = int(total["duplicatedLines"])
    if write_baseline:
        keep = []
        if baseline_path.is_file():
            keep = [
                line.rstrip("\n")
                for line in baseline_path.read_text(encoding="utf-8").splitlines()
                if line.startswith("# Cost:")
            ]
        header = [
            "# Copy guard baseline: clones and duplicated lines may only go down.",
            "# Raise a count only for a deliberate kept copy in the same PR, with a Cost: line in the PR body.",
            "# Regenerate after a dedup with: python3 -I scripts/check.py jscpd --baseline",
        ]
        baseline_path.write_text(
            "\n".join(header + keep + [f"clones {clones}", f"duplicated_lines {lines}"])
            + "\n",
            encoding="utf-8",
        )
        out.write(
            f"jscpd-check: wrote {baseline_rel} with {clones} clones and {lines} duplicated lines\n"
        )
        return 0
    counts = {}
    for raw in baseline_path.read_text(encoding="utf-8").splitlines():
        parts = raw.split()
        if len(parts) == 2 and re.fullmatch(r"[0-9]+", parts[1]):
            counts[parts[0]] = int(parts[1])
    if "clones" not in counts or "duplicated_lines" not in counts:
        err.write(
            f"jscpd-check: {baseline_rel} needs clones and duplicated_lines lines\n"
        )
        return 1
    base_clones = counts["clones"]
    base_lines = counts["duplicated_lines"]
    if base:
        commit_reader = RepoReader(root, "commit", base)
        if commit_reader.exists(baseline_rel):
            base_counts = {}
            for raw in commit_reader.read_text(baseline_rel).splitlines():
                parts = raw.split()
                if len(parts) == 2 and re.fullmatch(r"[0-9]+", parts[1]):
                    base_counts[parts[0]] = int(parts[1])
            for key in ("clones", "duplicated_lines"):
                value = counts.get(key, 0)
                old = base_counts.get(key, 0)
                if value > old:
                    err.write(
                        f"jscpd-check: baseline {key} {value} is above the base of {old}; "
                        "baselines may only go down\n"
                    )
                    return 1
    if clones > base_clones or lines > base_lines:
        if clones > base_clones:
            err.write(
                f"jscpd-check: clones {clones}, above the baseline of {base_clones} "
                f"(+{clones - base_clones})\n"
            )
        if lines > base_lines:
            err.write(
                f"jscpd-check: duplicated lines {lines}, above the baseline of {base_lines} "
                f"(+{lines - base_lines})\n"
            )
        err.write("jscpd-check: copies in this run:\n")
        for item in sorted(
            report.get("duplicates", []),
            key=lambda d: (
                d["firstFile"]["name"],
                d["firstFile"]["start"],
                d["secondFile"]["name"],
                d["secondFile"]["start"],
            ),
        ):
            first = item["firstFile"]
            second = item["secondFile"]
            err.write(
                f"  {first['name']}:{first['start']}-{first['end']} <-> "
                f"{second['name']}:{second['start']}-{second['end']} "
                f"({item['lines']} lines)\n"
            )
        err.write(
            f"jscpd-check: remove the new copy, or raise {baseline_rel} in the same PR "
            "with a Cost: line\n"
        )
        return 1
    if clones < base_clones or lines < base_lines:
        out.write(
            f"jscpd-check: clones {clones} and duplicated lines {lines} are below the "
            f"baseline {base_clones}/{base_lines}; lower {baseline_rel}\n"
        )
    out.write(
        f"jscpd-check: {clones} clones, {lines} duplicated lines, within the baseline\n"
    )
    return 0


def jscpd_selftest(root, out, err):
    with tempfile.TemporaryDirectory(prefix="check-jscpd-selftest-") as dil:
        probe = Path(dil)
        (probe / ".config").mkdir()
        (probe / ".config" / "jscpd-baseline.txt").write_text(
            "clones 1\nduplicated_lines 10\n", encoding="utf-8"
        )
        fake = probe / "fake_jscpd.py"
        fake.write_text(
            "import json, os, pathlib, sys\n"
            "args = sys.argv[1:]\n"
            "out = pathlib.Path(args[args.index('--output') + 1])\n"
            "report = {\n"
            "    'statistics': {'total': {\n"
            "        'clones': int(os.environ['PROBE_CLONES']),\n"
            "        'duplicatedLines': int(os.environ['PROBE_LINES']),\n"
            "    }},\n"
            "    'duplicates': [{\n"
            "        'firstFile': {'name': 'a.rs', 'start': 1, 'end': 10},\n"
            "        'secondFile': {'name': 'b.rs', 'start': 1, 'end': 10},\n"
            "        'lines': 10,\n"
            "    }],\n"
            "}\n"
            "(out / 'jscpd-report.json').write_text(json.dumps(report), encoding='utf-8')\n",
            encoding="utf-8",
        )
        env1 = os.environ.copy()
        env1.update({"PROBE_CLONES": "1", "PROBE_LINES": "10"})
        rc = run_jscpd(
            probe, io.StringIO(), io.StringIO(), False, [sys.executable, str(fake)], env1
        )
        if rc != 0:
            err.write("jscpd-check: selftest baseline run failed\n")
            return 1
        env2 = os.environ.copy()
        env2.update({"PROBE_CLONES": "2", "PROBE_LINES": "20"})
        o2 = io.StringIO()
        e2 = io.StringIO()
        rc = run_jscpd(
            probe, o2, e2, False, [sys.executable, str(fake)], env2
        )
        combined = o2.getvalue() + e2.getvalue()
        if rc == 0:
            err.write("jscpd-check: a raised count passed in the selftest\n")
            return 1
        if "clones 2, above the baseline of 1" not in combined:
            err.write("jscpd-check: the raised count was not reported\n")
            err.write(combined)
            return 1
        if "a.rs:1-10 <-> b.rs:1-10" not in combined:
            err.write("jscpd-check: the copy was not printed\n")
            err.write(combined)
            return 1
    out.write("jscpd-check: selftest ok\n")
    return 0


def cmd_jscpd(root, out, err, selftest=False, write_baseline=False, command=None, base=None):
    if selftest:
        return jscpd_selftest(root, out, err)
    return run_jscpd(
        root, out, err, write_baseline, command or ["jscpd"], os.environ.copy(), base
    )


def cmd_rules(root, out, err):
    if not need_ast_grep(root, "ast-rules", err):
        return 1
    p = subprocess.run(
        [
            "ast-grep",
            "scan",
            "-c",
            ".config/sgconfig.yml",
            "--filter",
            "^(doc-attribute|bool-alias|attribute-suppress|test-sleep|store-positional-get)$",
            "--json=stream",
            "crates",
        ],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.returncode > 1 or (p.returncode == 1 and not p.stdout.strip()):
        if p.stderr:
            err.write(p.stderr)
        err.write("ast-rules: ast-grep could not scan\n")
        return 1
    base = Path(root).resolve()
    fails = []
    sleep_lines = set()
    for raw in p.stdout.splitlines():
        if not raw.strip():
            continue
        try:
            hit = json.loads(raw)
        except json.JSONDecodeError:
            continue
        file_name = hit.get("file", "")
        try:
            rel = Path(file_name).resolve().relative_to(base).as_posix()
        except ValueError:
            rel = file_name.replace(os.sep, "/")
        line = hit.get("range", {}).get("start", {}).get("line", 0) + 1
        if hit.get("ruleId") == "test-sleep":
            sleep_lines.add((rel, line))
        fails.append(
            f"ast-rules: {rel}:{line}: {hit.get('message', '')} ({hit.get('ruleId', '')})"
        )
    crates = base / "crates"
    if crates.is_dir():
        for path in sorted(crates.glob("**/*.rs")):
            try:
                text = path.read_text(encoding="utf-8")
            except OSError:
                continue
            if "ast-grep-ignore" not in text:
                continue
            rel = path.relative_to(base).as_posix()
            for lineno, line in enumerate(text.splitlines(), 1):
                if "ast-grep-ignore" in line:
                    fails.append(
                        f"ast-rules: {rel}:{lineno}: ast-grep-ignore is not allowed "
                        "(0 ceiling); fix the finding instead"
                    )
    sleep_call = re.compile(r"(?<![\w.])(?:[A-Za-z_]\w*::)*(?:thread::)?sleep\s*\(")
    ui_tests = crates / "ui" / "src" / "tests"
    if ui_tests.is_dir():
        for path in sorted(ui_tests.glob("**/*.rs")):
            if path.name == "support.rs":
                continue
            try:
                text = path.read_text(encoding="utf-8")
            except OSError:
                continue
            if "sleep" not in text:
                continue
            masked = mask_rust(text)
            rel = path.relative_to(base).as_posix()
            for match in sleep_call.finditer(masked):
                line = masked.count("\n", 0, match.start()) + 1
                if (rel, line) in sleep_lines:
                    continue
                fails.append(
                    f"ast-rules: {rel}:{line}: tests wait for the condition with "
                    "wait_until or a channel, not thread::sleep (masked)"
                )
    if fails:
        for line in sorted(fails):
            err.write(f"{line}\n")
        return 1
    out.write("ast-rules: new ast-grep bans pass\n")
    return 0


def cmd_nextest(root, out, err):
    root = Path(root)
    path = root / ".config" / "nextest.toml"
    if not path.is_file():
        err.write("nextest-check: missing .config/nextest.toml\n")
        return 1
    text = path.read_text(encoding="utf-8")
    names = {
        match.group(1)
        for match in re.finditer(
            r"\btest\(\s*=?\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)", text
        )
    }
    if not names:
        out.write("nextest-check: no test filters\n")
        return 0
    corpus = "\n".join(
        p.read_text(encoding="utf-8", errors="ignore")
        for p in sorted((root / "crates").glob("**/*.rs"))
    )
    missing = sorted(
        name
        for name in names
        if not re.search(r"\bfn\s+" + re.escape(name) + r"\b", corpus)
    )
    if missing:
        for name in missing:
            err.write(f"nextest-check: filter names a deleted or missing test: {name}\n")
        return 1
    out.write(
        f"nextest-check: {len(names)} nextest test filters name existing tests\n"
    )
    return 0


def cmd_ast_test(root, out, err):
    if not need_ast_grep(root, "ast-grep-test", err):
        return 1
    p = subprocess.run(
        ["ast-grep", "test", "-c", ".config/sgconfig.yml", "--skip-snapshot-tests"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.returncode != 0:
        if p.stdout:
            err.write(p.stdout)
        if p.stderr:
            err.write(p.stderr)
        err.write("ast-grep-test: ast-grep rule tests failed\n")
        return 1
    out.write("ast-grep-test: ast-grep rules pass their cases\n")
    return 0


def cmd_deny(root, out, err):
    p = subprocess.run(
        [
            "cargo",
            "deny",
            "--config",
            ".config/deny.toml",
            "check",
            "advisories",
            "licenses",
            "bans",
            "sources",
        ],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.returncode != 0:
        if p.stdout:
            out.write(p.stdout)
        if p.stderr:
            err.write(p.stderr)
        err.write("deny: cargo deny checks failed\n")
        return 1
    out.write("deny: cargo deny checks pass\n")
    return 0


def cmd_shear(root, out, err):
    p = subprocess.run(
        ["cargo", "shear"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if p.returncode != 0:
        if p.stdout:
            out.write(p.stdout)
        if p.stderr:
            err.write(p.stderr)
        err.write("shear: cargo shear failed\n")
        return 1
    out.write("shear: cargo shear passes\n")
    return 0


def load_wincheck(root):
    path = root / "scripts" / "wincheck.py"
    spec = importlib.util.spec_from_file_location("kagan_check_wincheck", path)
    if spec is None or spec.loader is None:
        raise ImportError(f"cannot load {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules["kagan_check_wincheck"] = module
    spec.loader.exec_module(module)
    return module


def cmd_wincheck(root, out, err, repo=".", base=None):
    if base is None:
        base, rc = resolve_base(root, None, "wincheck", err)
        if rc:
            return rc
    try:
        module = load_wincheck(root)
        return module.run(repo, base, out=out)
    except Exception:
        traceback.print_exc(file=err)
        return 1


def run_one(fn):
    log = io.StringIO()
    try:
        rc = fn(log)
    except Exception:
        traceback.print_exc(file=log)
        rc = 1
    return rc, log.getvalue()


def cmd_all(root, out, err, no_jscpd=False, base_arg=None, body_file=None):
    body_path = None
    if body_file is not None:
        body_path = Path(body_file)
        if not body_path.is_absolute():
            body_path = root / body_path
        if not body_path.is_file():
            err.write(f"ready: missing body file {body_file}\n")
            return 1
    checks_to_require = [("typos", "cargo install typos-cli --version {want} --locked")]
    if not no_jscpd:
        checks_to_require.append(("jscpd", "npm install -g jscpd@{want}"))
    checks_to_require.insert(
        1, ("ast-grep", "cargo install ast-grep --version {want} --locked")
    )
    for name, install_template in checks_to_require:
        want = read_version(root, name)
        install = install_template.format(want=want)
        if not need_tool(root, name, want, install, "ready", err):
            return 1
    base, rc = resolve_base(root, base_arg, "ready", err)
    if rc:
        return rc
    p = git(root, ["diff", "--name-only", base, "HEAD"])
    if p.returncode != 0:
        if p.stderr:
            err.write(p.stderr)
        return 1
    files = p.stdout.splitlines()
    scope_input = "\n".join(files) + ("\n" if files else "")
    scope = subprocess.run(
        ["sh", str(root / "scripts" / "ci-changes.sh")],
        cwd=root,
        input=scope_input,
        capture_output=True,
        text=True,
    )
    if scope.returncode != 0:
        if scope.stderr:
            err.write(scope.stderr)
        err.write("ready: scripts/ci-changes.sh failed\n")
        return 1
    skip_rust = "skip" in scope.stdout.splitlines()
    checks = []

    def add(name, fn):
        checks.append((name, fn))

    add("typos", lambda log: cmd_typos(root, log, log))
    add("glossary", lambda log: cmd_glossary(root, log, log, base))
    add("leftover", lambda log: cmd_leftover(root, log, log))
    add("test-env", lambda log: cmd_test_env(root, log, log))
    add(
        "comments",
        lambda log: cmd_comments(root, log, log, base=base),
    )
    if not skip_rust:
        if not no_jscpd:
            add(
                "jscpd",
                lambda log: cmd_jscpd(root, log, log, base=base),
            )
        add("ast-rules", lambda log: cmd_rules(root, log, log))
        add("ast-test", lambda log: cmd_ast_test(root, log, log))
        add("nextest", lambda log: cmd_nextest(root, log, log))
        add("reachability", lambda log: cmd_reachability(root, log, log))
        add("size-budget", lambda log: cmd_size_budget(root, log, log, base=base))
        add("crate-boundaries", lambda log: cmd_crate_boundaries(root, log, log))
        add("clippy-sync", lambda log: cmd_clippy_sync(root, log, log))
        add("module-cycles", lambda log: cmd_module_cycles(root, log, log, base=base))
        add("notices", lambda log: cmd_notices(root, log, log))
        add("view-colors", lambda log: cmd_view_colors(root, log, log, base=base))
        add("wincheck", lambda log: cmd_wincheck(root, log, log, ".", base))
        add("deny", lambda log: cmd_deny(root, log, log))
        add("shear", lambda log: cmd_shear(root, log, log))
        add("fmt", lambda log: cmd_fmt(root, log, log))
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, len(checks))) as pool:
        futures = [pool.submit(run_one, fn) for _, fn in checks]
        results = [future.result() for future in futures]
    total = 0
    passed = 0
    bad = False
    for (name, _fn), (rc, log) in zip(checks, results):
        total += 1
        if rc == 0:
            passed += 1
            out.write(f"ok   {name}\n")
        else:
            out.write(f"FAIL {name}\n")
            for line in log.splitlines():
                err.write(f"     {line}\n")
            bad = True
        if skip_rust and name == "comments":
            out.write("skip rust checks (docs-only diff)\n")
    if body_path is not None:
        cost_lines = []
        for (name, _fn), (_rc, log) in zip(checks, results):
            if name == "size-budget":
                cost_lines.extend(
                    line for line in log.splitlines() if line.startswith("Cost:")
                )
        body_text = body_path.read_text(encoding="utf-8")
        env = os.environ.copy()
        env["SIZE_COST"] = "\n".join(cost_lines)
        ui_diff = git(
            root, ["diff", "--name-only", "--diff-filter=d", base, "HEAD"]
        )
        env.pop("UI_CHANGED", None)
        if ui_diff.returncode == 0 and any(
            is_user_facing_ui(path)
            for path in ui_diff.stdout.splitlines()
            if path
        ):
            env["UI_CHANGED"] = "1"
        env.pop("REMOVED_UX", None)
        removed_base = removed_ux_base(root, base)
        if removed_base is None:
            err.write("ready: removed-ux base has no merge-base with HEAD\n")
            return 1
        removed_items = removed_ux_items(root, removed_base)
        if removed_items:
            env["REMOVED_UX"] = "\n".join(
                f"removed-ux: {item}" for item in removed_items
            )
        blog = io.StringIO()
        rc = cmd_pr_body(root, blog, blog, body_text, env)
        total += 1
        if rc == 0:
            passed += 1
            out.write("ok   body\n")
        else:
            out.write("FAIL body\n")
            for line in blog.getvalue().splitlines():
                err.write(f"     {line}\n")
            bad = True
    if bad:
        err.write(f"ready: {passed}/{total} checks passed\n")
        return 1
    rev = git(root, ["rev-parse", "--short", "HEAD"])
    sha = rev.stdout.strip() if rev.returncode == 0 else ""
    out.write(f"READY {sha} {passed}/{total}\n")
    return 0


def git_fixture_commit(repo, message="base"):
    env = os.environ.copy()
    env.update(
        {
            "GIT_AUTHOR_NAME": "t",
            "GIT_AUTHOR_EMAIL": "t@example.com",
            "GIT_COMMITTER_NAME": "t",
            "GIT_COMMITTER_EMAIL": "t@example.com",
        }
    )
    for args in (
        ["git", "init", "-q", "-b", "main"],
        ["git", "config", "user.email", "t@example.com"],
        ["git", "config", "user.name", "t"],
        ["git", "config", "commit.gpgsign", "false"],
        ["git", "add", "-A"],
        ["git", "commit", "-q", "-m", message],
    ):
        p = subprocess.run(args, cwd=repo, capture_output=True, text=True, env=env)
        if p.returncode != 0:
            raise RuntimeError(f"{args}: {p.stdout}\n{p.stderr}")


def cmd_selftest(root, out, err):
    ok = True

    def check(name, condition, detail=""):
        nonlocal ok
        if condition:
            out.write(f"ok   {name}\n")
        else:
            out.write(f"FAIL {name}{(': ' + detail) if detail else ''}\n")
            ok = False

    check(
        "product filter",
        is_product_file("crates/ui/src/lib.rs")
        and not is_product_file("crates/ui/src/tests.rs")
        and not is_product_file("crates/ui/src/foo_test.rs")
        and not is_product_file("crates/ui/src/tests/helper.rs")
        and not is_product_file("crates/ui/target/out.rs")
        and not is_product_file("vendor/kit/src/lib.rs")
        and is_product_file("vendor/kit/src/lib.rs", "vendor"),
    )

    shot = "https://github.com/user-attachments/assets/" + os.urandom(16).hex()
    check(
        "screenshot key lowercases scheme and host",
        screenshot_key(f"HTTPS://GITHUB.COM/user-attachments/assets/AbC?x=1#f")
        == "https://github.com/user-attachments/assets/AbC",
    )

    def pr(body, env=None, root_override=None, base=None):
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_pr_body(root_override or root, o, e, body, env or {}, base)
        return rc, o.getvalue() + e.getvalue()

    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n")
    check("pr-body valid", rc == 0, log)
    rc, log = pr("## What\nChanged.\n")
    check("pr-body missing why", rc == 1 and "first two headings" in log, log)
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n\nCloses #3\n")
    check("pr-body closes placement", rc == 1 and "Closes line must be the first" in log, log)
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n\n" + "a" * 1200)
    check("pr-body length", rc == 1 and "limit is 1200" in log, log)
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n", {"SIZE_COST": "Cost: x"})
    check("pr-body cost", rc == 1 and "the body needs the line: Cost: x" in log, log)
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\nCost: one\n\nBetween.\n\nCost: two\n",
        {"SIZE_COST": "Cost: one\nCost: two"},
    )
    check("pr-body multiple cost lines", rc == 0, log)
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n", {"UI_CHANGED": "1"})
    check("pr-body screens", rc == 1 and "Screens:" in log, log)
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nScreens: none, internal refactor\n",
        {"UI_CHANGED": "1"},
    )
    check("pr-body screens none with reason", rc == 0, log)
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nScreens: none\n",
        {"UI_CHANGED": "1"},
    )
    check("pr-body screens none needs reason", rc == 1, log)
    ui = "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nScreens: threads\n"
    rc, log = pr(ui, {"UI_CHANGED": "1"})
    check("pr-body ui needs screenshot", rc == 1 and "embedded screenshot" in log, log)
    rc, log = pr(ui + "\n![after](/tmp/after.png)\n", {"UI_CHANGED": "1"})
    check(
        "pr-body ui rejects local screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(ui + f"\n![after]({shot})\n", {"UI_CHANGED": "1"})
    check("pr-body ui markdown screenshot", rc == 0, log)
    rc, log = pr(ui + f'\n<img width="400" src="{shot}">\n', {"UI_CHANGED": "1"})
    check("pr-body ui html screenshot", rc == 0, log)
    rc, log = pr(ui + '\n<img src="/tmp/after.png">\n', {"UI_CHANGED": "1"})
    check(
        "pr-body ui rejects local html screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(
        ui + f'\n<img src="/tmp/after.png" data-src="{shot}">\n',
        {"UI_CHANGED": "1"},
    )
    check(
        "pr-body ui rejects data-src screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(ui + "\n`![a](https://example.com/a.png)`\n", {"UI_CHANGED": "1"})
    check(
        "pr-body ui rejects backticked screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(
        ui + "\n```\n![a](https://example.com/a.png)\n```\n",
        {"UI_CHANGED": "1"},
    )
    check(
        "pr-body ui rejects fenced screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(ui + "\n![a](https://...)\n", {"UI_CHANGED": "1"})
    check(
        "pr-body ui rejects template screenshot",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(ui + "\n![a](https://example.com/a.png)\n", {"UI_CHANGED": "1"})
    check(
        "pr-body ui rejects non-GitHub screenshot host",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    rc, log = pr(
        ui + f"\n![a](https://gist.githubusercontent.com/u/raw/{shot})\n",
        {"UI_CHANGED": "1"},
    )
    check(
        "pr-body ui rejects gist screenshot host",
        rc == 1 and "embedded screenshot" in log,
        log,
    )
    common_scene = ui.replace("Screens: threads", "Screens: common") + f"\n![after]({shot})\n"
    rc, log = pr(common_scene, {"UI_CHANGED": "1"})
    check(
        "pr-body rejects common as a scene",
        rc == 1 and "unknown scene" in log,
        log,
    )
    bad_scene = ui.replace("Screens: threads", "Screens: not-a-scene") + f"\n![after]({shot})\n"
    rc, log = pr(bad_scene, {"UI_CHANGED": "1"})
    check("pr-body rejects unknown scene", rc == 1 and "unknown scene" in log, log)
    good_scene = ui.replace("Screens: threads", "Screens: threads (page pixels skipped)") + f"\n![after]({shot})\n"
    rc, log = pr(good_scene, {"UI_CHANGED": "1"})
    check("pr-body accepts scene note", rc == 0, log)
    with tempfile.TemporaryDirectory(prefix="check-selftest-log-") as tmp:
        probe = Path(tmp)
        (probe / "scripts" / "smoke-scenes").mkdir(parents=True)
        (probe / "scripts" / "smoke-scenes" / "threads.sh").write_text("#!/bin/sh\n", encoding="utf-8")
        (probe / "README.md").write_text("base\n", encoding="utf-8")
        git_fixture_commit(probe, f"chore: old screenshot {shot}")
        body = ui + f"\n![after]({shot})\n"
        rc, log = pr(body, {"UI_CHANGED": "1"}, probe)
        check(
            "pr-body rejects screenshot already in git log",
            rc == 1 and "already appears in git log" in log,
            log,
        )
        body = ui + f"\n![after]({shot}?v=w3-a#frag)\n"
        rc, log = pr(body, {"UI_CHANGED": "1"}, probe)
        check(
            "pr-body rejects reused screenshot with query or fragment",
            rc == 1 and "already appears in git log" in log,
            log,
        )
    long_url = shot + "-" + "a" * 120
    long_body = ui + "".join(f"\n![shot {i}]({long_url}{i})" for i in range(8))
    rc, log = pr(long_body, {"UI_CHANGED": "1"})
    check(
        "pr-body images outside length",
        len(long_body) > 1200 and rc == 0,
        log,
    )
    long_html = ui + "".join(
        f'\n<img width="400" src="{long_url}{i}">' for i in range(8)
    )
    rc, log = pr(long_html, {"UI_CHANGED": "1"})
    check(
        "pr-body html images outside length",
        len(long_html) > 1200 and rc == 0,
        log,
    )
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nPlain body.\n", {}
    )
    check("pr-body non-ui without screenshot", rc == 0, log)
    rc, log = pr("## What\nChanged.\nScreens: threads\n\n## Why\nBecause.\n")
    check(
        "pr-body rejects Screens in What",
        rc == 1 and "## Notes or ## Test plan" in log,
        log,
    )
    rc, log = pr(
        f"## What\nChanged.\n\n![after]({shot})\n\n## Why\nBecause.\n"
    )
    check(
        "pr-body rejects images in What",
        rc == 1 and "## Notes or ## Test plan" in log,
        log,
    )
    rc, log = pr(
        f"## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\n![a]({shot})\n![b]({shot}?v=2)\n"
    )
    check(
        "pr-body rejects duplicate screenshot URL",
        rc == 1 and "duplicate screenshot URL" in log and shot in log,
        log,
    )
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\n"
        "Screens: none, metal unavailable locally\n",
        {"UI_CHANGED": "1"},
    )
    check(
        "pr-body screens none rejects skip excuse",
        rc == 1 and "real capture" in log and "local-environment" in log,
        log,
    )
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nScreens: none, too short\n",
        {"UI_CHANGED": "1"},
    )
    check(
        "pr-body screens none rejects short reason",
        rc == 1 and "15 characters" in log,
        log,
    )
    removed_env = {"REMOVED_UX": "removed-ux: Op variant Op.Drop was removed"}
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n", removed_env)
    check(
        "pr-body removed-ux requires line",
        rc == 1 and "Removed-UX:" in log,
        log,
    )
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\nRemoved-UX: gone\n",
        removed_env,
    )
    check(
        "pr-body removed-ux needs reason",
        rc == 1 and "at least 10 characters" in log,
        log,
    )
    rc, log = pr(
        "## What\nChanged.\n\n## Why\nBecause.\n\nRemoved-UX: Drop is replaced by Archive\n",
        removed_env,
    )
    check("pr-body removed-ux line", rc == 0, log)
    with tempfile.TemporaryDirectory(prefix="check-selftest-pr-body-base-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / "crates" / "domain" / "src" / "op").mkdir(parents=True)
        (probe / "crates" / "ui" / "src").mkdir(parents=True)
        (probe / "docs").mkdir()
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate domain 4\ncrate ui 1\n",
            encoding="utf-8",
        )
        (probe / "crates" / "domain" / "src" / "op" / "mod.rs").write_text(
            "pub enum Op {\n    Keep,\n    Drop,\n}\n", encoding="utf-8"
        )
        (probe / "crates" / "ui" / "src" / "lib.rs").write_text(
            "fn ui() {}\n", encoding="utf-8"
        )
        (probe / "docs" / "behaviour.md").write_text(
            "# Behaviour\n\n## What\n\n### Keep\n", encoding="utf-8"
        )
        git_fixture_commit(probe, "base")
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate domain 3\ncrate ui 3\n",
            encoding="utf-8",
        )
        (probe / "crates" / "domain" / "src" / "op" / "mod.rs").write_text(
            "pub enum Op {\n    Keep,\n}\n", encoding="utf-8"
        )
        (probe / "crates" / "ui" / "src" / "lib.rs").write_text(
            "fn ui() {}\nfn paint() {}\nfn seed() {}\n", encoding="utf-8"
        )
        git_fixture_commit(probe, "feature")
        plain = "## What\nChanged.\n\n## Why\nBecause.\n"
        rc, log = pr(
            plain,
            {"UI_CHANGED": "", "REMOVED_UX": ""},
            probe,
            "HEAD~1",
        )
        check(
            "pr-body --base computes SIZE_COST locally",
            rc == 1
            and "the body needs the line: Cost: product Rust went from main's 5 to 6 (+1)."
            in log,
            log,
        )
        cost_body = (
            plain
            + "\nCost: product Rust went from main's 5 to 6 (+1).\n\n"
            "Cost: ui prod Rust went from main's 1 to 3; ceiling raised from 1 to 3.\n"
        )
        rc, log = pr(
            cost_body,
            {"UI_CHANGED": "", "REMOVED_UX": ""},
            probe,
            "HEAD~1",
        )
        check("pr-body --base accepts local SIZE_COST lines", rc == 0, log)
        rc, log = pr(
            plain,
            {"SIZE_COST": "", "REMOVED_UX": ""},
            probe,
            "HEAD~1",
        )
        check(
            "pr-body --base computes UI_CHANGED locally",
            rc == 1 and "Screens:" in log,
            log,
        )
        ui_body = plain + "\n## Notes\nScreens: none, logic-only refactor here\n"
        rc, log = pr(
            ui_body,
            {"SIZE_COST": "", "REMOVED_UX": ""},
            probe,
            "HEAD~1",
        )
        check("pr-body --base accepts local UI_CHANGED with screens none", rc == 0, log)
        rc, log = pr(
            plain,
            {"SIZE_COST": "", "UI_CHANGED": ""},
            probe,
            "HEAD~1",
        )
        check(
            "pr-body --base computes REMOVED_UX locally",
            rc == 1 and "Removed-UX:" in log,
            log,
        )
        removed_body = plain + "\nRemoved-UX: Drop is replaced by Archive\n"
        rc, log = pr(
            removed_body,
            {"SIZE_COST": "", "UI_CHANGED": ""},
            probe,
            "HEAD~1",
        )
        check("pr-body --base accepts local REMOVED_UX line", rc == 0, log)
        rc, log = pr(
            plain,
            {"SIZE_COST": "", "UI_CHANGED": "", "REMOVED_UX": ""},
            probe,
            "HEAD~1",
        )
        check("pr-body --base preserves explicit env values", rc == 0, log)
        rc, log = pr(plain, {}, probe, "not-a-ref")
        check(
            "pr-body --base rejects invalid base",
            rc == 1 and "not-a-ref" in log,
            log,
        )

    def uic(paths):
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_ui_changed(root, o, e, "\n".join(paths) + "\n")
        return rc, o.getvalue() + e.getvalue()

    check("ui-changed source", uic(["crates/ui/src/lib.rs"])[0] == 0)
    check("ui-changed ui tests", uic(["crates/ui/src/tests/kagan/mod.rs"])[0] == 1)
    check(
        "ui-changed ui integration tests",
        uic(["crates/ui/tests/fixtures/keys.txt"])[0] == 1,
    )
    check("ui-changed ui test file", uic(["crates/ui/src/web_page_test.rs"])[0] == 1)
    check(
        "ui-changed ui kagan tests.rs",
        uic(["crates/ui/src/kagan/tests.rs"])[0] == 1,
    )
    check(
        "ui-changed host_client non-visual",
        uic(["crates/ui/src/host_client.rs", "crates/ui/src/host_client/events.rs"])[0] == 1,
    )
    check("ui-changed host_client views non-visual", uic(["crates/ui/src/host_client/views.rs"])[0] == 1)
    check("ui-changed kit", uic(["vendor/kit/src/component/icon.rs"])[0] == 0)
    check("ui-changed webview", uic(["crates/webview/src/macos/page.rs"])[0] == 0)
    check("ui-changed assets", uic(["assets/brand/kagan-logo-white.svg"])[0] == 0)
    check(
        "ui-changed notices",
        uic(["assets/THIRD-PARTY-NOTICES.txt"])[0] == 1,
    )
    check("ui-changed docs", uic(["docs/architecture.md"])[0] == 1)
    check("ui-changed crate docs", uic(["crates/ui/AGENTS.md"])[0] == 1)

    def beh(paths, title, body):
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_behaviour(root, o, e, "\n".join(paths) + "\n", title, body)
        return rc, o.getvalue() + e.getvalue()

    check("behaviour docs title still checks core", beh(["crates/core/src/lib.rs"], "docs: x", "")[0] == 1)
    check("behaviour store code", beh(["crates/store/src/lib.rs"], "chore: x", "")[0] == 1)
    check("behaviour domain code", beh(["crates/domain/src/lib.rs"], "refactor: x", "")[0] == 1)
    check(
        "behaviour unchanged short reason",
        beh(["crates/core/src/lib.rs"], "fix: x", "Behaviour: unchanged, why\n")[0] == 1,
    )
    check(
        "behaviour unchanged",
        beh(
            ["crates/core/src/lib.rs"],
            "fix: x",
            "Behaviour: unchanged, no user-visible change\n",
        )[0]
        == 0,
    )
    check(
        "behaviour doc file",
        beh(["crates/core/src/lib.rs", "docs/behaviour.md"], "feat(scope): x", "")[0] == 0,
    )
    check("behaviour tests", beh(["crates/core/src/foo_test.rs"], "fix: x", "")[0] == 0)

    with tempfile.TemporaryDirectory(prefix="check-selftest-removed-ux-") as tmp:
        probe = Path(tmp)
        domain_op = probe / "crates" / "domain" / "src" / "op"
        cli_op = probe / "crates" / "kg" / "src" / "cli" / "op"
        domain_op.mkdir(parents=True)
        cli_op.mkdir(parents=True)
        (probe / "docs").mkdir()
        mod_text = "pub enum Op {\n    Keep,\n    Drop,\n}\n"
        other_text = "pub enum OtherOp {\n    Alpha,\n    Keep,\n}\n"
        helpers_text = "".join(f"pub fn helper_{i}() {{}}\n" for i in range(200))
        cli_text = "pub enum Op {\n    Keep,\n    Drop,\n}\n"
        prefs_text = (
            'pub const KEEP_KEY: &str = "keep-key";\n'
            'pub const DROP_KEY: &str = "drop-key";\n'
        )
        preview_text = "pub enum PreviewOp {\n    Keep,\n    DropPreview,\n}\n"
        behaviour_text = (
            "# Behaviour\n\n## Section\n\n### Keep\n\n### Drop\n\n"
            "## Thread\n\n### Delete\n\n## Automation\n\n### Delete\n"
        )
        (domain_op / "mod.rs").write_text(mod_text, encoding="utf-8")
        (domain_op / "other.rs").write_text(other_text, encoding="utf-8")
        (domain_op / "helpers.rs").write_text(helpers_text, encoding="utf-8")
        (cli_op / "mod.rs").write_text(cli_text, encoding="utf-8")
        preview_path = probe / "crates" / "domain" / "src" / "preview.rs"
        preview_path.write_text(preview_text, encoding="utf-8")
        (probe / "crates" / "domain" / "src" / "prefs.rs").write_text(
            prefs_text, encoding="utf-8"
        )
        (probe / "docs" / "behaviour.md").write_text(behaviour_text, encoding="utf-8")
        git_fixture_commit(probe)

        def removed():
            o = io.StringIO()
            e = io.StringIO()
            rc = cmd_removed_ux(probe, o, e, "HEAD")
            return rc, o.getvalue() + e.getvalue()

        (domain_op / "mod.rs").write_text(
            mod_text.replace("    Drop,\n", ""), encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux detects Op variant removal",
            rc == 1 and "Op.Drop" in log,
            log,
        )
        (domain_op / "mod.rs").write_text(mod_text, encoding="utf-8")

        (cli_op / "mod.rs").write_text(
            cli_text.replace("    Drop,\n", ""), encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux detects CLI variant removal",
            rc == 1 and "CLI command variant Op.Drop" in log,
            log,
        )
        (cli_op / "mod.rs").write_text(cli_text, encoding="utf-8")

        (probe / "crates" / "domain" / "src" / "prefs.rs").write_text(
            prefs_text.replace('pub const DROP_KEY: &str = "drop-key";\n', ""),
            encoding="utf-8",
        )
        rc, log = removed()
        check(
            "removed-ux detects preference key removal",
            rc == 1 and "preference key 'drop-key'" in log,
            log,
        )
        preview_path.write_text(
            preview_text.replace("    DropPreview,\n", ""), encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux scans every file under crates/domain/src",
            rc == 1 and "PreviewOp.DropPreview" in log,
            log,
        )
        preview_path.write_text(preview_text, encoding="utf-8")

        (probe / "crates" / "domain" / "src" / "prefs.rs").write_text(
            prefs_text, encoding="utf-8"
        )

        (probe / "docs" / "behaviour.md").write_text(
            behaviour_text.replace("### Drop\n", ""), encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux detects behaviour heading removal",
            rc == 1 and "heading 'Drop'" in log,
            log,
        )
        (probe / "docs" / "behaviour.md").write_text(behaviour_text, encoding="utf-8")

        (probe / "docs" / "behaviour.md").write_text(
            behaviour_text.replace("## Automation\n\n### Delete\n", "## Automation\n"),
            encoding="utf-8",
        )
        rc, log = removed()
        check(
            "removed-ux detects a duplicated ### heading by its ## section",
            rc == 1 and "heading 'Delete'" in log and "Automation" in log,
            log,
        )
        (probe / "docs" / "behaviour.md").write_text(behaviour_text, encoding="utf-8")

        (domain_op / "other.rs").write_text(
            "pub enum OtherOp {\n    Keep,\n}\n", encoding="utf-8"
        )
        (domain_op / "moved.rs").write_text(other_text, encoding="utf-8")
        rc, log = removed()
        check(
            "removed-ux allows moving an enum between files",
            rc == 0,
            log,
        )
        (domain_op / "moved.rs").write_text(
            "pub enum MovedOp {\n    Alpha,\n}\n", encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux does not mask a removed variant behind another enum",
            rc == 1 and "OtherOp.Alpha" in log,
            log,
        )
        (domain_op / "moved.rs").unlink()
        (domain_op / "other.rs").write_text(other_text, encoding="utf-8")

        (domain_op / "helpers.rs").write_text(
            "pub fn helper_0() {}\n", encoding="utf-8"
        )
        rc, log = removed()
        check(
            "removed-ux ignores pure helper deletion",
            rc == 0,
            log,
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-removed-ux-base-") as tmp:
        probe = Path(tmp)
        (probe / "docs").mkdir()
        (probe / "crates" / "domain" / "src" / "op").mkdir(parents=True)
        (probe / "docs" / "behaviour.md").write_text(
            "# Behaviour\n\n## What\n\n### Keep\n", encoding="utf-8"
        )
        (probe / "crates" / "domain" / "src" / "op" / "mod.rs").write_text(
            "pub enum Op {\n    Keep,\n}\n", encoding="utf-8"
        )
        git_fixture_commit(probe)
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_removed_ux(probe, o, e, "not-a-ref")
        check(
            "removed-ux invalid base exits 2",
            rc == 2 and "not a commit" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        env = os.environ.copy()
        env.update(
            {
                "GIT_AUTHOR_NAME": "t",
                "GIT_AUTHOR_EMAIL": "t@example.com",
                "GIT_COMMITTER_NAME": "t",
                "GIT_COMMITTER_EMAIL": "t@example.com",
            }
        )
        subprocess.run(
            ["git", "checkout", "-q", "-b", "upstream"],
            cwd=probe,
            check=True,
            capture_output=True,
            env=env,
        )
        (probe / "docs" / "behaviour.md").write_text(
            "# Behaviour\n\n## What\n\n### Keep\n\n### Upstream\n", encoding="utf-8"
        )
        subprocess.run(
            ["git", "add", "-A"], cwd=probe, check=True, capture_output=True, env=env
        )
        subprocess.run(
            ["git", "commit", "-q", "-m", "upstream"],
            cwd=probe,
            check=True,
            capture_output=True,
            env=env,
        )
        subprocess.run(
            ["git", "checkout", "-q", "main"],
            cwd=probe,
            check=True,
            capture_output=True,
            env=env,
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_removed_ux(probe, o, e, "upstream")
        check(
            "removed-ux compares against the merge-base with the base ref",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-notices-") as tmp:
        probe = Path(tmp)
        (probe / "assets").mkdir()
        (probe / "Cargo.lock").write_text("lock one\n", encoding="utf-8")
        digest = hashlib.sha256(b"lock one\n").hexdigest()
        (probe / "assets" / "THIRD-PARTY-NOTICES.txt").write_text(
            f"notices\ncargo-lock {digest}\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_notices(probe, o, e)
        check("notices match", rc == 0, o.getvalue() + e.getvalue())
        (probe / "Cargo.lock").write_text("lock two\n", encoding="utf-8")
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_notices(probe, o, e)
        check(
            "notices mismatch",
            rc == 1 and "third-party-notices.sh" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    probes = [
        ("colour literal", "color literal", "const C: u32 = 0x2a251f_u32;"),
        ("colour literal with alpha", "color literal", "const C: u32 = 0x2a251fff;"),
        ("raw button", " button: ", 'fn f() { let _ = Button::new("x"); }'),
        ("numeric px", " px: ", "fn f() { let _ = px(4.); }"),
        ("rems", " rems: ", "fn f() { let _ = rems(2.); }"),
        ("opacity", " opacity: ", "fn f() { let _ = div().opacity(0.4); }"),
        ("thick border", " border: ", "fn f() { let _ = div().border_2(); }"),
        ("geometry const", " const: ", "const W: f32 = 4.;"),
        ("shorthand", " shorthand: ", "fn f() { let _ = div().gap_2(); }"),
        ("rounded px", " rounded: ", "fn f() { let _ = div().rounded(px(4.)); }"),
    ]
    with tempfile.TemporaryDirectory(prefix="check-selftest-view-") as tmp:
        probe = Path(tmp)
        (probe / "crates" / "ui" / "src").mkdir(parents=True)
        for name, label, source in probes:
            (probe / "crates" / "ui" / "src" / "paint.rs").write_text(
                source, encoding="utf-8"
            )
            o = io.StringIO()
            e = io.StringIO()
            rc = cmd_view_colors(probe, o, e, str(probe))
            check(
                f"view-colors {name}",
                rc == 1 and label in (o.getvalue() + e.getvalue()),
                o.getvalue() + e.getvalue(),
            )
        (probe / "crates" / "ui" / "src" / "paint.rs").unlink()
        kagan_design = probe / "crates" / "ui" / "src" / "kagan" / "design"
        kagan_design.mkdir(parents=True)
        (kagan_design / "paint.rs").write_text("const C: u32 = 0x2a251f_u32;\n", encoding="utf-8")
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_view_colors(probe, o, e, str(probe))
        check(
            "view-colors kagan/design is not exempt",
            rc == 1 and "color literal" in (o.getvalue() + e.getvalue()),
            o.getvalue() + e.getvalue(),
        )
        (kagan_design / "paint.rs").unlink()
        (probe / "crates" / "ui" / "src" / "design").mkdir(parents=True)
        (probe / "crates" / "ui" / "src" / "design" / "paint.rs").write_text(
            "const C: u32 = 0x2a251f_u32;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_view_colors(probe, o, e, str(probe))
        check("view-colors exact design prefix exempt", rc == 0, o.getvalue() + e.getvalue())
        shared = probe / "crates" / "ui-shared" / "src"
        shared.mkdir(parents=True)
        (shared / "paint.rs").write_text("fn f() { let _ = px(4.); }\n", encoding="utf-8")
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_view_colors(probe, o, e, str(probe))
        check(
            "view-colors scans ui-shared",
            rc == 1 and " px: " in (o.getvalue() + e.getvalue()),
            o.getvalue() + e.getvalue(),
        )
        (shared / "paint.rs").unlink()
    with tempfile.TemporaryDirectory(prefix="check-selftest-design-base-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        src = probe / "crates" / "ui" / "src"
        src.mkdir(parents=True)
        (src / "paint.rs").write_text("fn f() { let _ = px(4.); }\n", encoding="utf-8")
        (probe / ".config" / "design-baseline.txt").write_text(
            "crates/ui/src/paint.rs px: 1\n", encoding="utf-8"
        )
        git_fixture_commit(probe)
        (probe / ".config" / "design-baseline.txt").write_text(
            "crates/ui/src/paint.rs px: 2\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_view_colors(probe, o, e, ".", False, "HEAD")
        check(
            "view-colors base ratchet rejects raised baseline",
            rc == 1 and "may only go down" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-size-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        budget = "allow_expect 0\nvendor_ceiling 0\ncrate a 1\n"
        (probe / ".config" / "size-budget.txt").write_text(budget, encoding="utf-8")
        (probe / "crates" / "a" / "src" / "lib.rs").write_text(
            "fn a() {}\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e)
        check(
            "size-budget pass",
            rc == 0 and "size-budget: 1 product lines" in o.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 0\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e)
        check(
            "size-budget cap",
            rc == 1 and "above its ceiling of 0" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e)
        check(
            "size-budget missing crate ceiling",
            rc == 1 and "no crate ceiling" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
    with tempfile.TemporaryDirectory(prefix="check-selftest-size-base-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 2\nmax_impl Thing 1\n",
            encoding="utf-8",
        )
        (probe / "crates" / "a" / "src" / "lib.rs").write_text(
            "pub struct Thing;\nimpl Thing {}\n", encoding="utf-8"
        )
        git_fixture_commit(probe)
        (probe / "crates" / "a" / "src" / "small.rs").write_text("fn small() {}\n", encoding="utf-8")
        (probe / "crates" / "a" / "src" / "lib.rs").write_text(
            "pub struct Thing;\nimpl Thing {}\nfn b() {}\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e, "HEAD")
        check(
            "size-budget base rejects new micro-file",
            rc == 1 and "new micro-file" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "crates" / "a" / "src" / "small.rs").unlink()
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 3\nmax_impl Thing 1\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e, "HEAD")
        check(
            "size-budget base allows raised ceiling with Cost line",
            rc == 0 and "Cost:" in o.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "crates" / "a" / "src" / "other.rs").write_text("impl Thing {}\n", encoding="utf-8")
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 4\nmax_impl Thing 2\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e, "HEAD")
        check(
            "size-budget base rejects raised max_impl",
            rc == 1 and "max_impl Thing rose" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "crates" / "a" / "src" / "other.rs").unlink()
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 3\nmax_impl Thing 1\n",
            encoding="utf-8",
        )
        (probe / "crates" / "a" / "src" / "two.rs").write_text(
            "impl Widget {}\n", encoding="utf-8"
        )
        (probe / "crates" / "a" / "src" / "three.rs").write_text(
            "impl Widget {}\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e, "HEAD")
        check(
            "size-budget rejects unlisted impl scatter",
            rc == 1 and "impl Widget spans 2 files" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-size-nobase-") as tmp:
        probe = Path(tmp)
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        (probe / "crates" / "a" / "src" / "lib.rs").write_text(
            "fn a() {}\n", encoding="utf-8"
        )
        git_fixture_commit(probe)
        (probe / ".config").mkdir()
        (probe / ".config" / "size-budget.txt").write_text(
            "allow_expect 0\nvendor_ceiling 0\ncrate a 1\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e, "HEAD")
        check(
            "size-budget base without budget file",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-cycles-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        src.mkdir(parents=True)
        (probe / ".config").mkdir()
        (src / "lib.rs").write_text("mod a;\nmod b;\n", encoding="utf-8")
        (src / "a.rs").write_text(
            "use crate::b::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        (src / "b.rs").write_text(
            "use crate::a::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "module-cycles rejects new cycle with witness",
            rc == 1 and "a.rs -> b.rs -> a.rs" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (src / "b.rs").write_text(
            "#[cfg(test)]\nmod tests {\n"
            "    use crate::a::Thing;\n"
            "    fn t() { let _ = Thing; }\n"
            "}\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "module-cycles ignores cfg(test) imports",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )
        (src / "b.rs").write_text(
            "use crate::a::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, write_baseline=True)
        o = io.StringIO()
        e = io.StringIO()
        rc2 = cmd_module_cycles(probe, o, e)
        check(
            "module-cycles accepts a tree matching its baseline",
            rc == 0 and rc2 == 0,
            o.getvalue() + e.getvalue(),
        )
        git_fixture_commit(probe)
        baseline = probe / ".config" / "module-cycles-baseline.txt"
        baseline.write_text(
            baseline.read_text(encoding="utf-8")
            + "a:crates/a/src/x.rs,crates/a/src/y.rs\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, base="HEAD")
        check(
            "module-cycles base ratchet rejects a raised baseline",
            rc == 1 and "baseline gained" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-cycles-shrink-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        src.mkdir(parents=True)
        (probe / ".config").mkdir()
        (src / "lib.rs").write_text("mod a;\nmod b;\nmod c;\n", encoding="utf-8")
        (src / "a.rs").write_text(
            "use crate::b::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        (src / "b.rs").write_text(
            "use crate::c::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        (src / "c.rs").write_text(
            "use crate::a::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, write_baseline=True)
        check(
            "module-cycles writes a three-file SCC baseline",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )
        git_fixture_commit(probe)
        (src / "b.rs").write_text(
            "use crate::a::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        (src / "c.rs").write_text("pub struct Thing;\n", encoding="utf-8")
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, base="HEAD")
        check(
            "module-cycles accepts a shrunk SCC before lowering the baseline",
            rc == 0 and "within the baseline" in o.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, write_baseline=True)
        check(
            "module-cycles rewrites a shrunk SCC baseline",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, base="HEAD")
        check(
            "module-cycles accepts a shrunk SCC after lowering the baseline",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )
        (src / "lib.rs").write_text(
            "mod a;\nmod b;\nmod c;\nmod d;\n", encoding="utf-8"
        )
        (src / "d.rs").write_text(
            "use crate::b::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        (src / "a.rs").write_text(
            "use crate::d::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e, base="HEAD")
        check(
            "module-cycles rejects adding a file to a baselined SCC",
            rc == 1 and "new cycle" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-inline-mod-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        child_dir = src / "parent"
        child_dir.mkdir(parents=True)
        (src / "lib.rs").write_text("mod parent;\n", encoding="utf-8")
        (src / "parent.rs").write_text(
            "mod child;\nuse crate::parent::child::Thing;\npub struct Parent;\n",
            encoding="utf-8",
        )
        (child_dir / "child.rs").write_text(
            "pub struct Thing;\npub struct Local;\n"
            "mod helper {\n    use super::Local;\n    pub fn at() { let _ = Local; }\n}\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "inline mod super resolves to the child file, not its parent",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-cfg-field-mod-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text(
            "mod sibling;\n"
            "mod a {\n"
            "    struct Watch {\n"
            "        #[cfg(test)]\n"
            "        one: usize,\n"
            '        #[cfg(any(test, feature = "test"))]\n'
            "        two: usize,\n"
            "    }\n"
            "}\n"
            "mod b {\n"
            "    use super::sibling::Thing;\n"
            "    pub fn f(_: Thing) {}\n"
            "}\n",
            encoding="utf-8",
        )
        (src / "sibling.rs").write_text(
            "use crate::Thing;\npub struct Thing;\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "cfg(test) struct fields do not swallow a sibling inline mod",
            rc == 1 and "lib.rs -> sibling.rs -> lib.rs" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-pub-in-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text("mod parent;\nmod leaf;\n", encoding="utf-8")
        (src / "parent.rs").write_text(
            "use crate::leaf::Thing;\npub struct Parent;\n", encoding="utf-8"
        )
        (src / "leaf.rs").write_text(
            "pub(in crate::parent) struct Thing;\npub struct Leaf;\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "pub(in crate::parent) does not create a dependency edge",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )

    bare_block = (
        "fn f(&mut self) {\n"
        "    #[cfg(test)]\n"
        "    {\n"
        "        self.reads += 1;\n"
        "    }\n"
        "    let Some(grid) = next() else { return; };\n"
        "}\n"
    )
    stripped_bare = strip_test_items(bare_block)
    check(
        "strip_test_items stops at the end of a bare cfg(test) block",
        "self.reads" not in stripped_bare and "let Some(grid)" in stripped_bare,
        stripped_bare,
    )

    tl_mid = (
        "#[cfg(test)]\n"
        "thread_local! {\n"
        "    static X: Cell<usize> = const { Cell::new(0) };\n"
        "}\n"
        "pub fn kept() {}\n"
    )
    stripped_tl_mid = strip_test_items(tl_mid)
    check(
        "strip_test_items strips mid-file thread_local! without swallowing next item",
        "thread_local" not in stripped_tl_mid and "pub fn kept() {}" in stripped_tl_mid,
        stripped_tl_mid,
    )

    tl_eof = (
        "pub fn kept() {}\n"
        "#[cfg(test)]\n"
        "thread_local! {\n"
        "    static X: Cell<usize> = const { Cell::new(0) };\n"
        "}\n"
    )
    stripped_tl_eof = strip_test_items(tl_eof)
    check(
        "strip_test_items strips thread_local! at EOF without semicolon",
        bool(test_item_ranges(tl_eof))
        and "thread_local" not in stripped_tl_eof
        and "pub fn kept() {}" in stripped_tl_eof,
        stripped_tl_eof,
    )

    nested_arrow = (
        "let _ = S {\n"
        "    #[cfg(test)]\n"
        "    field: match x { Some(_) => 1, None => 2 } + Wrap { a: 3 }.a,\n"
        "    kept: 1,\n"
        "};\n"
    )
    stripped_arrow = strip_test_items(nested_arrow)
    check(
        "strip_test_items ignores nested match arrows inside a list item",
        "field:" not in stripped_arrow
        and ".a" not in stripped_arrow
        and "kept: 1," in stripped_arrow,
        stripped_arrow,
    )

    angle_cases = [
        ("if a < b", "#[cfg(test)] if a < b { work(); }\nfn keep() {}\n", "work"),
        ("const shift", "#[cfg(test)] const N: usize = 1 << 4;\nfn keep() {}\n", "1 << 4"),
        ("let cmp", "#[cfg(test)] let flag = a < b;\nfn keep() {}\n", "flag"),
        ("list cmp", "let _ = [#[cfg(test)] a < b, keep];\n", "a < b"),
    ]
    for label, source, needle in angle_cases:
        stripped_case = strip_test_items(source)
        check(
            f"strip_test_items strips {label} cleanly",
            bool(test_item_ranges(source))
            and needle not in stripped_case
            and "keep" in stripped_case,
            stripped_case,
        )

    generic_field = (
        "struct S {\n"
        "    #[cfg(test)]\n"
        "    field: HashMap<A, B>,\n"
        "    kept: usize,\n"
        "}\n"
    )
    stripped_field = strip_test_items(generic_field)
    check(
        "strip_test_items keeps generic struct field together until trailing comma",
        "HashMap" not in stripped_field
        and "B>," not in stripped_field
        and "kept: usize," in stripped_field,
        stripped_field,
    )

    generic_variant = (
        "enum E {\n"
        "    #[cfg(test)]\n"
        "    Variant(HashMap<A, B>),\n"
        "    Kept,\n"
        "}\n"
    )
    stripped_variant = strip_test_items(generic_variant)
    check(
        "strip_test_items keeps generic enum variant together until trailing comma",
        "HashMap" not in stripped_variant
        and "B>)," not in stripped_variant
        and "Kept," in stripped_variant,
        stripped_variant,
    )

    if_else = (
        "#[cfg(test)]\n"
        "if cond { a(); } else if other { b(); } else { c(); }\n"
        "#[cfg(not(test))]\n"
        "{ prod(); }\n"
    )
    stripped_if_else = strip_test_items(if_else)
    check(
        "strip_test_items strips full cfg(test) if/else chain",
        "a()" not in stripped_if_else
        and "else" not in stripped_if_else
        and "b()" not in stripped_if_else
        and "c()" not in stripped_if_else
        and "prod();" in stripped_if_else,
        stripped_if_else,
    )

    with tempfile.TemporaryDirectory(prefix="check-selftest-inline-acp-") as tmp:
        probe = Path(tmp)
        src = probe / "crates" / "a" / "src"
        acp = src / "acp"
        acp.mkdir(parents=True)
        (src / "lib.rs").write_text("mod acp;\n", encoding="utf-8")
        (acp / "mod.rs").write_text(
            "mod transport;\n"
            "mod startup {\n    use super::transport::Progress;\n"
            "    pub fn f() { let _ = Progress; }\n}\n"
            "pub struct Entry;\n",
            encoding="utf-8",
        )
        (acp / "transport.rs").write_text(
            "use crate::acp::Entry;\npub struct Progress;\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_module_cycles(probe, o, e)
        check(
            "inline mod super resolves a sibling module file",
            rc == 1
            and "acp/mod.rs -> acp/transport.rs -> acp/mod.rs" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-glossary-") as tmp:
        probe = Path(tmp)
        (probe / "docs").mkdir()
        base_context = (
            "# Context\n\n```glossary-ban\nAdd-on\tPlugin\n```\n\n"
            "```glossary-exceptions\n# term\tpath_contains\tline_contains\treason\n"
            "Add-on\tlegacy\told\tkept\n```\n"
        )
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        (probe / "crates" / "a" / "src" / "legacy.rs").write_text(
            "// old Add-on\n", encoding="utf-8"
        )
        (probe / "docs" / "CONTEXT.md").write_text(base_context, encoding="utf-8")
        git_fixture_commit(probe)
        (probe / "docs" / "CONTEXT.md").write_text(
            base_context.replace("```\n", "Add-on\tnew\tnew\tnew exception\n```\n"),
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_glossary(probe, o, e, "HEAD")
        check(
            "glossary base ratchet rejects new exception",
            rc == 1 and "above the base" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "docs" / "CONTEXT.md").write_text(
            base_context.replace(
                "Add-on\tlegacy\told\tkept\n",
                "Add-on\tlegacy\told\tkept\nAdd-on\tlegacy\tmissing\tstale\n",
            ),
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_glossary(probe, o, e)
        check(
            "glossary rejects a stale exception matching zero hits",
            rc == 1
            and "stale exception" in e.getvalue()
            and "missing" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        o = io.StringIO()
        e = io.StringIO()
        (probe / "docs" / "CONTEXT.md").write_text(base_context, encoding="utf-8")
        rc = cmd_glossary(probe, o, e)
        check(
            "glossary accepts a matching exception",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-rules-") as tmp:
        probe = Path(tmp)
        cfg = probe / ".config"
        cfg.mkdir()
        shutil.copy(root / ".config" / "sgconfig.yml", cfg / "sgconfig.yml")
        shutil.copytree(root / ".config" / "ast-grep", cfg / "ast-grep")
        (probe / "scripts").mkdir()
        shutil.copy(
            root / "scripts" / "ast-grep-version", probe / "scripts" / "ast-grep-version"
        )

        def rule_case(rel, source, expect, name):
            crates = probe / "crates"
            if crates.exists():
                shutil.rmtree(crates)
            path = probe / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(source, encoding="utf-8")
            o = io.StringIO()
            e = io.StringIO()
            rc = cmd_rules(probe, o, e)
            check(name, rc == 1 and expect in e.getvalue(), o.getvalue() + e.getvalue())

        rule_case(
            "crates/x/src/lib.rs",
            '#[doc = "bad"]\npub fn f() {}\n',
            "doc-attribute",
            "ast rule rejects #[doc = ...]",
        )
        rule_case(
            "crates/x/src/lib.rs",
            "type Flag = bool;\n",
            "bool-alias",
            "ast rule rejects bool alias",
        )
        rule_case(
            "crates/x/src/lib.rs",
            "#[allow(dead_code)]\nfn f() {}\n",
            "attribute-suppress",
            "ast rule rejects dead_code allow",
        )
        rule_case(
            "crates/x/src/lib.rs",
            "#[cfg_attr(\n    unix,\n    expect(unused_variables, reason = \"x\")\n)]\nfn f() {}\n",
            "attribute-suppress",
            "ast rule rejects multiline unused expect",
        )
        rule_case(
            "crates/ui/src/tests/probe.rs",
            "fn f() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
            "test-sleep",
            "ast rule rejects sleep in ui tests",
        )
        rule_case(
            "crates/ui/src/tests/probe.rs",
            "fn f() { assert_eq!(std::thread::sleep(std::time::Duration::from_millis(1)), ()); }\n",
            "thread::sleep",
            "ast rule rejects sleep hidden in a macro",
        )
        rule_case(
            "crates/x/src/lib.rs",
            "// ast-grep-ignore: narrative -- explained\nfn f() {}\n",
            "ast-grep-ignore",
            "ast rule rejects ast-grep-ignore comments",
        )
        rule_case(
            "crates/store/src/store/probe.rs",
            "fn f(row: &Row) { let _: i64 = row.get(0); }\n",
            "store-positional-get",
            "ast rule rejects positional store get",
        )
        crates = probe / "crates"
        if crates.exists():
            shutil.rmtree(crates)
        support = probe / "crates" / "ui" / "src" / "tests" / "kagan" / "support.rs"
        support.parent.mkdir(parents=True)
        support.write_text(
            "fn f() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_rules(probe, o, e)
        check(
            "ast rule allows sleep in support.rs",
            rc == 0,
            o.getvalue() + e.getvalue(),
        )
        if crates.exists():
            shutil.rmtree(crates)
        probe_src = probe / "crates" / "x" / "src" / "tests" / "probe.rs"
        probe_src.parent.mkdir(parents=True)
        probe_src.write_text(
            '#[test]\nfn t() { let key = "KG_OTHER"; let _ = std::env::var(key); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects variable indirection",
            rc == 1 and "dynamic expression" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        probe_src.write_text(
            '#[test]\nfn t() { let _ = std::env::var("KG_UNREVIEWED"); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects unreviewed literal",
            rc == 1 and "KG_UNREVIEWED" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        probe_src.write_text(
            '#[cfg(unix)]\n#[test]\nfn t() { let _ = std::env::var(\n    "KG_UNREVIEWED",\n); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects multiline literal",
            rc == 1 and "KG_UNREVIEWED" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        probe_src.write_text(
            '#[cfg(\n    test\n)]\nfn t() { let _ = std::env::var(\n    "KG_UNREVIEWED",\n); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects multiline cfg(test)",
            rc == 1 and "KG_UNREVIEWED" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        probe_src.write_text(
            '#[test]\nfn t() { assert_eq!(std::env::var("KG_UNREVIEWED").ok(), None); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects env read hidden in a macro",
            rc == 1 and "KG_UNREVIEWED" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        probe_src.write_text(
            '#[test]\nfn t() { assert_eq!(std::env::var("KG_FOO").ok(), None); let _ = std::env::var("HOME"); }\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_test_env(probe, o, e)
        check(
            "test-env rejects a macro env read on the same line as an AST env read",
            rc == 1 and "KG_FOO" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-nextest-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        (probe / "crates" / "a" / "src" / "lib.rs").write_text(
            "fn existing_test() {}\n", encoding="utf-8"
        )
        (probe / ".config" / "nextest.toml").write_text(
            '[[profile.default.overrides]]\nfilter = \'test(existing_test) | test(deleted_test)\'\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_nextest(probe, o, e)
        check(
            "nextest check rejects a deleted test filter",
            rc == 1 and "deleted_test" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / ".config" / "nextest.toml").write_text(
            '[[profile.default.overrides]]\nfilter = \'test(existing_test)\'\n',
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_nextest(probe, o, e)
        check("nextest check accepts live filters", rc == 0, o.getvalue() + e.getvalue())

    with tempfile.TemporaryDirectory(prefix="check-selftest-reach-") as tmp:
        probe = Path(tmp)
        (probe / "crates" / "kg" / "src").mkdir(parents=True)
        (probe / "crates" / "core" / "src").mkdir(parents=True)
        (probe / "crates" / "kg" / "src" / "main.rs").write_text(
            "fn main() { kg_core::used(); }\n", encoding="utf-8"
        )
        (probe / "crates" / "core" / "src" / "lib.rs").write_text(
            "pub fn used() {}\npub fn dead() {}\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_reachability(probe, o, e)
        check(
            "reachability rejects dead public entrypoint",
            rc == 1 and "pub fn dead" in e.getvalue() and "pub fn used" not in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    o = io.StringIO()
    e = io.StringIO()
    rc = jscpd_selftest(root, o, e)
    check("jscpd selftest", rc == 0, o.getvalue() + e.getvalue())

    with tempfile.TemporaryDirectory(prefix="check-selftest-jscpd-base-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / ".config" / "jscpd-baseline.txt").write_text(
            "clones 1\nduplicated_lines 10\n", encoding="utf-8"
        )
        fake = probe / "fake_jscpd.py"
        fake.write_text(
            "import json, os, pathlib, sys\n"
            "args = sys.argv[1:]\n"
            "out = pathlib.Path(args[args.index('--output') + 1])\n"
            "report = {'statistics': {'total': {'clones': 1, 'duplicatedLines': 10}}, 'duplicates': []}\n"
            "(out / 'jscpd-report.json').write_text(json.dumps(report), encoding='utf-8')\n",
            encoding="utf-8",
        )
        git_fixture_commit(probe)
        (probe / ".config" / "jscpd-baseline.txt").write_text(
            "clones 2\nduplicated_lines 10\n", encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = run_jscpd(probe, o, e, False, [sys.executable, str(fake)], os.environ.copy(), "HEAD")
        check(
            "jscpd base ratchet rejects raised baseline",
            rc == 1 and "above the base of 1" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-clippy-sync-") as tmp:
        probe = Path(tmp)
        (probe / "crates" / "ui").mkdir(parents=True)
        (probe / "crates" / "ui-shared").mkdir(parents=True)
        root_clippy = """allow-expect-in-tests = true
allow-unwrap-in-tests = true
too-many-lines-threshold = 100
too-many-arguments-threshold = 7
cognitive-complexity-threshold = 25
await-holding-invalid-types = [
    { path = "tokio::sync::MutexGuard", reason = "no hold", allow-invalid = true },
]
disallowed-types = [
    { path = "std::process::Command", reason = "spawn" },
]
disallowed-methods = [
    { path = "std::fs::canonicalize", reason = "use dunce" },
]
"""
        ui_clippy = root_clippy.replace(
            '    { path = "std::fs::canonicalize", reason = "use dunce" },\n',
            '    { path = "std::fs::canonicalize", reason = "use dunce" },\n'
            '    { path = "gpui::rgb", reason = "colors" },\n',
        )
        (probe / "clippy.toml").write_text(root_clippy, encoding="utf-8")
        (probe / "crates" / "ui" / "clippy.toml").write_text(ui_clippy, encoding="utf-8")
        (probe / "crates" / "ui-shared" / "clippy.toml").write_text(
            root_clippy, encoding="utf-8"
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_clippy_sync(probe, o, e)
        check("clippy-sync clean fixture", rc == 0, o.getvalue() + e.getvalue())

        (probe / "crates" / "ui" / "clippy.toml").write_text(
            ui_clippy.replace("too-many-lines-threshold = 100", "too-many-lines-threshold = 90"),
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_clippy_sync(probe, o, e)
        check(
            "clippy-sync rejects a changed shared scalar key",
            rc == 1 and "too-many-lines-threshold" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "crates" / "ui" / "clippy.toml").write_text(
            ui_clippy.replace('    { path = "std::fs::canonicalize", reason = "use dunce" },\n', ""),
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_clippy_sync(probe, o, e)
        check(
            "clippy-sync rejects a missing shared disallowed method",
            rc == 1 and "std::fs::canonicalize" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )
        (probe / "crates" / "ui" / "clippy.toml").write_text(ui_clippy, encoding="utf-8")
        (probe / "crates" / "ui-shared" / "clippy.toml").write_text(
            root_clippy.replace('reason = "no hold"', 'reason = "other reason"'),
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_clippy_sync(probe, o, e)
        check(
            "clippy-sync rejects a changed shared await guard type",
            rc == 1 and "tokio::sync::MutexGuard" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    with tempfile.TemporaryDirectory(prefix="check-selftest-boundaries-") as tmp:
        probe = Path(tmp)
        (probe / "docs").mkdir()
        (probe / "docs" / "architecture.md").write_text(
            "```text\n"
            "kg ──► kg-client, kg-core, kg-domain, kg-kit, kg-plugins, kg-process, kg-protocol, kg-ui\n"
            "kg-client ──► kg-domain, kg-protocol\n"
            "kg-ui ──► kg-client, kg-core, kg-domain, kg-kit, kg-plugins, kg-ui-shared, kg-webview\n"
            "kg-phone ──► kg-client, kg-domain, kg-kit, kg-protocol, kg-ui-shared\n"
            "kg-ui-shared ──► kg-domain, kg-kit\n"
            "kg-plugins ──► kg-core, kg-domain, kg-process, kg-script\n"
            "kg-script ──►\n"
            "kg-protocol ──► kg-domain\n"
            "kg-core ──► kg-domain, kg-process, kg-store, kg-terminal\n"
            "kg-store ──► kg-domain\n"
            "kg-domain ──►\n"
            "kg-process ──►\n"
            "kg-terminal ──► kg-domain, kg-process\n"
            "kg-webview ──►\n"
            "kg-kit ──►\n"
            "kg-test-macro ──►\n"
            "xtask ──►\n"
            "```\n",
            encoding="utf-8",
        )
        for crate in (
            "domain",
            "store",
            "core",
            "protocol",
            "client",
            "phone",
            "ui-shared",
            "test-macro",
        ):
            lib_path = probe / "crates" / crate / "src" / "lib.rs"
            lib_path.parent.mkdir(parents=True, exist_ok=True)
            lib_path.write_text("#![forbid(unsafe_code)]\n", encoding="utf-8")

        def manifest_text(
            package_name, lints=True, edition=True, license_inherited=True
        ):
            lines = [
                "[package]",
                f'name = "{package_name}"',
                "edition.workspace = true" if edition else 'edition = "2024"',
                "license.workspace = true"
                if license_inherited
                else 'license = "MIT"',
            ]
            if lints:
                lines.extend(["", "[lints]", "workspace = true"])
            return "\n".join(lines) + "\n"

        members = {
            "domain": "kg-domain",
            "store": "kg-store",
            "core": "kg-core",
            "protocol": "kg-protocol",
            "client": "kg-client",
            "phone": "kg-phone",
            "ui-shared": "kg-ui-shared",
            "test-macro": "kg-test-macro",
            "kg": "kg",
            "ui": "kg-ui",
            "plugins": "kg-plugins",
            "script": "kg-script",
            "process": "kg-process",
            "terminal": "kg-terminal",
            "webview": "kg-webview",
        }
        for crate, package_name in members.items():
            folder = probe / "crates" / crate
            folder.mkdir(parents=True, exist_ok=True)
            (folder / "Cargo.toml").write_text(
                manifest_text(package_name), encoding="utf-8"
            )
        (probe / "xtask").mkdir(exist_ok=True)
        (probe / "xtask" / "Cargo.toml").write_text(
            manifest_text("xtask"), encoding="utf-8"
        )

        def make_meta(extra_deps=None):
            graph = {
                "kg": (["kg-client", "kg-core", "kg-domain", "kg-kit", "kg-plugins", "kg-process", "kg-protocol", "kg-ui"], ["kg-core", "kg-plugins", "kg-ui"]),
                "kg-client": (["kg-domain", "kg-protocol"], []),
                "kg-ui": (["kg-client", "kg-core", "kg-domain", "kg-kit", "kg-plugins", "kg-ui-shared", "kg-webview"], ["kg-core", "kg-plugins", "kg-store", "kg-kit", "kg-ui-shared"]),
                "kg-phone": (["kg-client", "kg-domain", "kg-kit", "kg-protocol", "kg-ui-shared"], []),
                "kg-ui-shared": (["kg-domain", "kg-kit"], []),
                "kg-plugins": (["kg-core", "kg-domain", "kg-process", "kg-script"], ["kg-core", "kg-store"]),
                "kg-script": ([], []),
                "kg-protocol": (["kg-domain"], []),
                "kg-core": (["kg-domain", "kg-process", "kg-store", "kg-terminal"], ["kg-core", "kg-store", "kg-terminal", "kg-test-macro"]),
                "kg-store": (["kg-domain"], []),
                "kg-domain": ([], []),
                "kg-process": ([], []),
                "kg-terminal": (["kg-domain", "kg-process"], []),
                "kg-webview": ([], []),
                "kg-kit": ([], []),
                "kg-test-macro": ([], []),
                "xtask": ([], []),
            }
            extra_deps = extra_deps or {}
            packages = []
            for name, (norm, dev) in graph.items():
                deps = [{"name": d, "kind": None} for d in norm]
                deps.extend({"name": d, "kind": "dev"} for d in dev)
                deps.extend(extra_deps.get(name, []))
                packages.append(
                    {
                        "id": name,
                        "name": name,
                        "dependencies": deps,
                        "features": (
                            {
                                "default": ["desktop"],
                                "desktop": ["dep:kg-plugins", "dep:kg-webview", "kg-ui-shared/desktop"],
                            }
                            if name == "kg-ui"
                            else {}
                        ),
                    }
                )
                if name == "kg-ui":
                    for dep in packages[-1]["dependencies"]:
                        if dep["kind"] is None and dep["name"] in ("kg-plugins", "kg-webview"):
                            dep["optional"] = True
            return {"packages": packages, "resolve": {"nodes": []}}

        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_crate_boundaries(probe, o, e, metadata=make_meta())
        check("crate-boundaries clean fixture", rc == 0, o.getvalue() + e.getvalue())

        domain_manifest = probe / "crates" / "domain" / "Cargo.toml"
        for label, kwargs, expected in (
            (
                "missing workspace lints",
                {"lints": False},
                "must declare [lints] workspace = true",
            ),
            (
                "edition not inherited",
                {"edition": False},
                "must inherit workspace edition",
            ),
            (
                "license not inherited",
                {"license_inherited": False},
                "must inherit workspace license",
            ),
        ):
            domain_manifest.write_text(
                manifest_text("kg-domain", **kwargs), encoding="utf-8"
            )
            o = io.StringIO()
            e = io.StringIO()
            rc = cmd_crate_boundaries(probe, o, e, metadata=make_meta())
            check(
                f"crate-boundaries rejects {label}",
                rc == 1 and expected in e.getvalue(),
                o.getvalue() + e.getvalue(),
            )
        domain_manifest.write_text(manifest_text("kg-domain"), encoding="utf-8")

        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_crate_boundaries(
            probe, o, e, metadata=make_meta({"kg-domain": [{"name": "tokio", "kind": None}]})
        )
        check(
            "crate-boundaries rejects normal tokio dep on kg-domain",
            rc == 1
            and "kg-domain must not depend on tokio" in e.getvalue()
            and "docs/architecture.md" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_crate_boundaries(
            probe, o, e, metadata=make_meta({"kg-store": [{"name": "tokio", "kind": "dev"}]})
        )
        check(
            "crate-boundaries rejects dev tokio dep on kg-store",
            rc == 1 and "kg-store must not depend on tokio" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_crate_boundaries(
            probe, o, e, metadata=make_meta({"xtask": [{"name": "tokio", "kind": None}]})
        )
        check(
            "crate-boundaries rejects normal tokio dep on xtask",
            rc == 1 and "xtask must not depend on tokio" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    if not ok:
        err.write("check.py: selftest failed\n")
        return 1
    out.write("check.py: selftest ok\n")
    return 0


def build_parser():
    parser = argparse.ArgumentParser(
        prog="check.py",
        description="Deterministic static checks for this repository.",
    )
    parser.add_argument(
        "--selftest",
        action="store_true",
        help="run built-in self-tests and exit",
    )
    sub = parser.add_subparsers(dest="command")
    p = sub.add_parser("all", help="run every check in parallel")
    p.add_argument("--no-jscpd", action="store_true")
    p.add_argument("--base")
    p.add_argument("body", nargs="?")
    p = sub.add_parser("typos", help="run typos with the pinned version")
    p = sub.add_parser("glossary", help="check docs/CONTEXT.md banned synonyms")
    p.add_argument("--base")
    p = sub.add_parser("leftover", help="reject TEMP/HACK comments and branch cache saves")
    p = sub.add_parser("test-env", help="check tests read only env vars they set")
    p = sub.add_parser("comments", help="check comment and doc-comment rules")
    p.add_argument("--staged", action="store_true")
    p.add_argument("--counts", action="store_true")
    p.add_argument("--base")
    p = sub.add_parser("jscpd", help="run the copy guard")
    p.add_argument("--selftest", action="store_true")
    p.add_argument("--baseline", action="store_true")
    p.add_argument("--base")
    p.add_argument("tool", nargs=argparse.REMAINDER)
    p = sub.add_parser("size-budget", help="check product Rust line budgets")
    p.add_argument("--base")
    p = sub.add_parser("reachability", help="check public entrypoints have callers from kg main")
    p = sub.add_parser("ast-rules", help="run new ast-grep bans over crates")
    p = sub.add_parser("ast-test", help="run ast-grep rule fixtures")
    p = sub.add_parser("nextest", help="check nextest filters name existing tests")
    p = sub.add_parser("deny", help="run cargo deny checks")
    p = sub.add_parser("shear", help="run cargo shear")
    p = sub.add_parser("module-cycles", help="check intra-crate module cycles")
    p.add_argument("--base")
    p.add_argument("--write-baseline", action="store_true")
    p = sub.add_parser("removed-ux", help="list removed Op variants, CLI commands, preference keys and headings")
    p.add_argument("--base")
    p = sub.add_parser("crate-boundaries", help="check the workspace crate graph")
    p = sub.add_parser("clippy-sync", help="check ui clippy.toml files match root shared keys")
    p = sub.add_parser("notices", help="check third-party notices match Cargo.lock")
    p = sub.add_parser("view-colors", help="check views use design tokens")
    p.add_argument("--baseline", action="store_true")
    p.add_argument("--base")
    p.add_argument("root", nargs="?", default=".")
    p = sub.add_parser("behaviour", help="check docs/behaviour.md for feat/fix PRs")
    p = sub.add_parser("ui-changed", help="exit 0 when stdin paths touch user-facing UI")
    p = sub.add_parser("pr-body", help="check a pull request body from stdin")
    p.add_argument("--base")
    p = sub.add_parser("wincheck", help="check cfg(unix) slips in the diff")
    p.add_argument("--base")
    p.add_argument("paths", nargs="*")
    p = sub.add_parser("fmt", help="run cargo fmt --check")
    return parser


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    parser = build_parser()
    if not argv or (
        argv[0].startswith("-") and argv[0] not in ("--selftest", "-h", "--help")
    ):
        argv = ["all"] + argv
    args = parser.parse_args(argv)
    root = ROOT
    os.chdir(root)
    out = sys.stdout
    err = sys.stderr
    if args.selftest and args.command is None:
        return cmd_selftest(root, out, err)
    command = args.command
    if command == "all":
        for key in UNSET_ENV:
            os.environ.pop(key, None)
        return cmd_all(root, out, err, args.no_jscpd, args.base, args.body)
    if command == "typos":
        return cmd_typos(root, out, err)
    if command == "glossary":
        return cmd_glossary(root, out, err, args.base)
    if command == "leftover":
        return cmd_leftover(root, out, err)
    if command == "test-env":
        return cmd_test_env(root, out, err)
    if command == "comments":
        return cmd_comments(root, out, err, args.staged, args.base, args.counts)
    if command == "jscpd":
        cmd = list(args.tool)
        if cmd and cmd[0] == "--":
            cmd = cmd[1:]
        return cmd_jscpd(root, out, err, args.selftest, args.baseline, cmd or None, args.base)
    if command == "size-budget":
        return cmd_size_budget(root, out, err, args.base)
    if command == "crate-boundaries":
        return cmd_crate_boundaries(root, out, err)
    if command == "clippy-sync":
        return cmd_clippy_sync(root, out, err)
    if command == "module-cycles":
        return cmd_module_cycles(root, out, err, args.base, args.write_baseline)
    if command == "removed-ux":
        return cmd_removed_ux(root, out, err, args.base)
    if command == "reachability":
        return cmd_reachability(root, out, err)
    if command == "ast-rules":
        return cmd_rules(root, out, err)
    if command == "ast-test":
        return cmd_ast_test(root, out, err)
    if command == "nextest":
        return cmd_nextest(root, out, err)
    if command == "deny":
        return cmd_deny(root, out, err)
    if command == "shear":
        return cmd_shear(root, out, err)
    if command == "notices":
        return cmd_notices(root, out, err)
    if command == "view-colors":
        return cmd_view_colors(root, out, err, args.root, args.baseline, args.base)
    if command == "behaviour":
        return cmd_behaviour(root, out, err, sys.stdin.read(), os.environ.get("TITLE", ""), os.environ.get("BODY", ""))
    if command == "ui-changed":
        return cmd_ui_changed(root, out, err, sys.stdin.read())
    if command == "pr-body":
        return cmd_pr_body(root, out, err, sys.stdin.read(), os.environ, args.base)
    if command == "wincheck":
        paths = args.paths
        if args.base is not None:
            repo = paths[0] if paths else "."
            base = args.base
        elif len(paths) == 2:
            repo, base = paths
        elif len(paths) == 0:
            repo, base = ".", None
        elif len(paths) == 1:
            if Path(paths[0]).exists() or paths[0] in (".", ".."):
                repo, base = paths[0], None
            else:
                repo, base = ".", paths[0]
        else:
            parser.error("wincheck takes a repo and base, or --base <ref>")
        return cmd_wincheck(root, out, err, repo, base)
    if command == "fmt":
        return cmd_fmt(root, out, err)
    parser.print_usage(err)
    return 2


if __name__ == "__main__":
    sys.exit(main())
