#!/usr/bin/env python3
import argparse
import concurrent.futures
import fnmatch
import hashlib
import importlib.util
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import traceback
from pathlib import Path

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
    if path.startswith(("crates/ui/", "vendor/kit/", "crates/webview/")):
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


def cmd_glossary(root, out, err):
    context = root / "docs" / "CONTEXT.md"
    try:
        lines = context.read_text(encoding="utf-8").splitlines()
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
                exc.append(raw)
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
    if not hits:
        out.write("glossary-check: no banned terms in scope\n")
        return 0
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
    failures = []
    for term, path, line_no, text in hits:
        allowed = False
        for t, path_sub, line_sub, _reason in exceptions:
            if t.lower() != term.lower():
                continue
            if path_sub != "*" and path_sub not in path:
                continue
            if line_sub != "*" and line_sub not in text:
                continue
            allowed = True
            break
        if not allowed:
            failures.append(f"{path}:{line_no}: {term!r} in {text}")
    if failures:
        for item in failures:
            err.write(f"glossary-check: {item}\n")
        return 1
    out.write("glossary-check: no banned terms in scope\n")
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


def cmd_test_env(root, out, err):
    reviewed = {
        "KG_TEST_DEFAULTS": "a test starts itself again as a child with this set",
        "KG_TEST_ID_HINT": "a test starts itself again as a child with this set",
        "KG_FAKE_ACP_DIR": "a test starts itself again as a fake ACP agent with this set",
        "KG_FAKE_PI_DIR": "a test starts itself again as a fake Pi agent with this set",
        "KAGAN_FETCH_CASE": "a test starts itself again as a child with this set",
        "KAGAN_FETCH_SOURCE": "a test starts itself again as a child with this set",
        "KAGAN_LOCALE_TEST": "a test starts itself again as a child with this set",
        "KG_SOCKET": "saved before a test sets it, then restored",
        "KG_ENVIRONMENT_ID": "saved before a test sets it, then restored",
        "KG_DATA_DIR": "saved before a test sets it, then restored",
        "KG_NO_START": "saved before a test sets it, then restored",
        "KG_UPDATE_CLI": "the developer's switch that rewrites book/src/cli.md",
        "KG_UPDATE_KEYS": "the developer's switch that rewrites book/src/keys.md",
    }
    read = re.compile(r'var(?:_os)?\(\s*"((?:KG|KAGAN)_[A-Z0-9_]*)"')
    errors = []
    reader = RepoReader(root, "tree")
    for path in reader.walk_files("crates", ".rs"):
        if "target" in path.split("/"):
            continue
        text = reader.read_text(path)
        lines = text.splitlines()
        if (
            "tests" in path.split("/")
            or path.rsplit("/", 1)[-1] == "tests.rs"
            or path.endswith("_test.rs")
        ):
            first = 1
        else:
            first = 1
            selected = []
            for index, line in enumerate(lines):
                if line.strip() == "#[cfg(test)]":
                    first = index + 1
                    selected = lines[index:]
                    break
            lines = selected
        for offset, line in enumerate(lines):
            number = first + offset
            for match in read.finditer(line):
                name = match.group(1)
                if name not in reviewed:
                    errors.append(
                        f"test-env-check: {path}:{number}: a test reads {name}, "
                        "which it did not set. Set it in the test, or review it and add it to REVIEWED."
                    )
    if errors:
        for line in errors:
            err.write(f"{line}\n")
        return 1
    out.write(
        f"test-env-check: tests read only variables they set ({len(reviewed)} reviewed names)\n"
    )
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
            existed = set(commit_reader.walk_files("crates", ""))
            for path, value in baseline.items():
                if path in base_baseline:
                    if value > base_baseline[path]:
                        fails.append(
                            f"{path}: baseline {value}, above the base of "
                            f"{base_baseline[path]} (comment-check --base)"
                        )
                elif path in existed and value > 0:
                    fails.append(
                        f"{path}: baseline {value}, above the base of 0 (comment-check --base)"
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
    counts = {}
    total = 0
    for path in product_files(reader):
        n = reader.read_bytes(path).count(b"\n")
        counts[path] = n
        total += n
    vendor_total = 0
    for path in reader.walk_files("vendor", ".rs"):
        if is_product_file(path, "vendor"):
            vendor_total += reader.read_bytes(path).count(b"\n")
    marker_total = 0
    for path in counts:
        text = reader.read_text(path)
        marker_total += sum(
            1 for line in text.split("\n") if re.search(r"#!?\[(allow|expect)\(", line)
        )
    base_total = None
    if base:
        commit_reader = RepoReader(root, "commit", base)
        base_total = sum(
            commit_reader.read_bytes(path).count(b"\n")
            for path in product_files(commit_reader)
        )
    budget_fails = []
    target = None
    vendor_ceiling = None
    marker_ceiling = None
    caps = {}
    for raw in budget_path.read_text(encoding="utf-8").splitlines():
        if raw.startswith("#") or not raw.split():
            continue
        fields = raw.split()
        key = fields[0]
        if key == "target":
            target = fields[1] if len(fields) > 1 else ""
            continue
        if key == "allow_expect":
            marker_ceiling = fields[1] if len(fields) > 1 else ""
            continue
        if key == "vendor_ceiling":
            vendor_ceiling = fields[1] if len(fields) > 1 else ""
            continue
        if len(fields) == 2 and is_num(fields[1]):
            caps[key] = int(fields[1])
            continue
        budget_fails.append(f"size-budget: bad line in {budget_rel}: {raw}")
    if not is_num(target):
        budget_fails.append(
            f'size-budget: {budget_rel} needs a "target <lines>" line'
        )
    if not is_num(vendor_ceiling):
        budget_fails.append(
            f'size-budget: {budget_rel} needs a "vendor_ceiling <lines>" line'
        )
    elif vendor_total > int(vendor_ceiling):
        budget_fails.append(
            f"size-budget: vendor Rust is {vendor_total} lines, above the ceiling of {vendor_ceiling}"
        )
    if not is_num(marker_ceiling):
        budget_fails.append(
            f'size-budget: {budget_rel} needs an "allow_expect <count>" ceiling'
        )
    elif marker_total > int(marker_ceiling):
        budget_fails.append(
            f"size-budget: product Rust has {marker_total} #[allow]/#[expect] markers, "
            f"above the ceiling of {marker_ceiling}"
        )
    for path, n in counts.items():
        if path in caps:
            if n > caps[path]:
                budget_fails.append(
                    f"size-budget: {path} is {n} lines, above its ceiling of {caps[path]}"
                )
        elif n > 600:
            budget_fails.append(
                f"size-budget: {path} is {n} lines; unlisted product files must stay at 600 or fewer"
            )
    for path in caps:
        if path not in counts:
            budget_fails.append(
                f"size-budget: {path} is listed in {budget_rel} but is not a product file; remove it"
            )
    all_fails = list(budget_fails)
    if not budget_fails:
        if base:
            delta = total - base_total
            sign = "+" if delta >= 0 else ""
            out.write(f"size-budget: base {base_total}, now {total} ({sign}{delta})\n")
            if delta > 0:
                out.write(
                    f"Cost: product Rust went from main's {base_total} to {total} (+{delta}).\n"
                )
        else:
            out.write(f"size-budget: {total} product lines\n")
        out.write(
            f"size-budget: {vendor_total} vendor lines, within the ceiling of "
            f"{vendor_ceiling} ({int(vendor_ceiling) - vendor_total} to spare)\n"
        )
    dead = git(
        root,
        [
            "grep",
            "-nE",
            r"#!?\[(cfg_attr\(.*, *)?(allow|expect)\(([^)]*[^A-Za-z_])?dead_code",
            "--",
            "crates/*.rs",
        ],
    ).stdout.splitlines()
    for line in dead:
        all_fails.append(
            f"size-budget: dead_code allow or expect; delete the dead item instead: {line}"
        )
    if all_fails:
        for line in sorted(all_fails):
            err.write(f"{line}\n")
        return 1
    return 0


def cmd_crate_boundaries(root, out, err):
    gpui = frozenset({"gpui-fast", "kg-kit"})
    expected = {
        "kg": {"kg-core", "kg-domain", "kg-plugins", "kg-process", "kg-protocol", "kg-ui", "kg-kit"},
        "kg-ui": {"kg-core", "kg-domain", "kg-plugins", "kg-protocol", "kg-watch", "kg-webview", "kg-kit"},
        "kg-plugins": {
            "kg-core",
            "kg-domain",
            "kg-process",
            "kg-script",
            "kg-watch",
        },
        "kg-script": set(),
        "kg-protocol": {"kg-domain", "kg-terminal"},
        "kg-core": {"kg-domain", "kg-process", "kg-store", "kg-terminal"},
        "kg-store": {"kg-domain"},
        "kg-domain": set(),
        "kg-process": set(),
        "kg-terminal": {"kg-process"},
        "kg-webview": {"kg-kit"},
        "kg-watch": set(),
        "kg-kit": set(),
    }
    workspace = set(expected)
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
    packages = meta.get("packages", [])
    by_name = {}
    id_to_name = {}
    for pkg in packages:
        by_name[pkg["name"]] = pkg
        id_to_name[pkg["id"]] = pkg["name"]
    resolve = meta.get("resolve") or {}
    nodes = {node["id"]: node for node in resolve.get("nodes", [])}

    def normal_dep_names(pkg_name):
        pkg = by_name[pkg_name]
        result = set()
        for dep in pkg.get("dependencies", []):
            if dep.get("kind") not in (None, "normal"):
                continue
            dep_name = dep["name"]
            if dep_name in workspace:
                result.add(dep_name)
        return result

    def gpui_reachable(from_name):
        start = by_name[from_name]["id"]
        seen = set()
        stack = [start]
        hit = []
        while stack:
            pid = stack.pop()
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
                kinds = dep.get("dep_kinds") or [{"kind": None}]
                if any(kind.get("kind") in (None, "normal") for kind in kinds):
                    stack.append(dep["pkg"])
        return sorted(set(hit))

    errors = []
    for crate in ("kg-domain", "kg-plugins"):
        if crate not in by_name:
            errors.append(f"missing {crate} package in cargo metadata")
            continue
        gpui_hits = gpui_reachable(crate)
        if gpui_hits:
            errors.append(
                f"{crate} must not depend on GPUI crates through normal dependencies; reachable: "
                + ", ".join(gpui_hits)
            )
    for pkg in packages:
        name = pkg["name"]
        if name not in workspace:
            continue
        for dep in pkg.get("dependencies", []):
            if dep.get("kind") not in (None, "normal"):
                continue
            dep_name = dep["name"]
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
    if errors:
        for line in errors:
            err.write(f"crate-boundaries: {line}\n")
        return 1
    out.write("crate-boundaries: workspace graph matches the EXPECTED table in this script\n")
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
        if "design" in path.parts or "theme" in path.parts:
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


def read_design_baseline(path):
    counts = {}
    if not path.is_file():
        return counts
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        path_part, _, value = line.rpartition(":")
        head, _, rule = path_part.strip().rpartition(" ")
        counts[(head, rule)] = int(value.strip())
    return counts


def cmd_view_colors(root, out, err, arg_root=".", write_baseline=False):
    scan_root = Path(arg_root)
    if not scan_root.is_absolute():
        scan_root = root / scan_root
    baseline_path = root / ".config" / "design-baseline.txt"
    errors = []
    counts = {}
    ui = scan_root / "crates" / "ui" / "src"
    for path in view_product_rs(ui):
        rel = path.relative_to(scan_root).as_posix()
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
    if errors:
        err.write("\n".join(errors) + "\n")
        return 1
    out.write("view-colors: views use theme tokens\n")
    return 0


def cmd_behaviour(root, out, err, paths_text, title, body):
    if not any(
        title.startswith(prefix)
        for prefix in ("feat:", "feat(", "feat!", "fix:", "fix(", "fix!")
    ):
        return 0
    code = False
    doc = False
    for path in paths_text.splitlines():
        if path == "docs/behaviour.md":
            doc = True
        elif (
            fnmatch.fnmatchcase(path, "crates/core/src/*tests*")
            or fnmatch.fnmatchcase(path, "crates/domain/src/*tests*")
            or fnmatch.fnmatchcase(path, "*_test.rs")
        ):
            continue
        elif fnmatch.fnmatchcase(path, "crates/core/src/*.rs") or fnmatch.fnmatchcase(
            path, "crates/domain/src/*.rs"
        ):
            code = True
    if not code or doc:
        return 0
    if any(line.startswith("Behaviour: unchanged") for line in body.splitlines()):
        return 0
    kind = title.split(":", 1)[0]
    err.write(
        f"behaviour-check: this {kind} changes kg-core or kg-domain code but not docs/behaviour.md.\n"
    )
    err.write(
        "behaviour-check: say the new behaviour there, or add a body line "
        "'Behaviour: unchanged, <why>'.\n"
    )
    return 1


MD_IMAGE = re.compile(r"!\[[^\]]*\]\(\s*https://\w[^\s)]+", re.I)
MD_IMAGE_ANY = re.compile(r"!\[[^\]]*\]\([^)]*\)")
HTML_IMAGE = re.compile(
    r"""<img\b[^>]*?(?<![\w-])src\s*=\s*["']?https://\w[^"'\s>]+""", re.I
)
HTML_IMAGE_ANY = re.compile(r"<img\b[^>]*>", re.I)


def has_embedded_screenshot(body):
    text = re.sub(r"```.*?```", "", body, flags=re.S)
    text = re.sub(r"`[^`\n]*`", "", text)
    return bool(MD_IMAGE.search(text) or HTML_IMAGE.search(text))


def body_prose(body):
    return HTML_IMAGE_ANY.sub("", MD_IMAGE_ANY.sub("", body))


def cmd_pr_body(root, out, err, body_text, env):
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
    want = env.get("SIZE_COST", "").strip()
    if want and want not in body:
        errors.append(f"the body needs the line: {want}")
    if env.get("UI_CHANGED") == "1":
        screens = next((line for line in lines if re.match(r"^Screens:", line)), "")
        if not re.match(r"^Screens: \w", screens):
            errors.append(
                'a user-facing UI change needs a "Screens: <scene>" line from sh scripts/smoke.sh --scene'
            )
        elif re.search(r"\b(browser|chat)\b", screens) and "skipped" not in screens.lower():
            errors.append(
                "browser and chat page pixels are skipped offscreen; say "
                '"skipped" on the Screens line so a skipped proof is not counted as proven'
            )
        if not has_embedded_screenshot(body):
            errors.append(
                "a user-facing UI change needs an embedded screenshot in the PR body: "
                "add ![after](https://...) or <img src=\"https://...\"> with an https:// URL "
                "(upload the image to the PR and paste its URL; local paths do not render on GitHub)"
            )
    if errors:
        for error in errors:
            err.write(f"pr-body-check: {error}\n")
        return 1
    out.write("pr-body-check: the body follows the template shape\n")
    return 0


def run_jscpd(root, out, err, write_baseline, command, env):
    baseline_path = root / ".config" / "jscpd-baseline.txt"
    baseline_rel = ".config/jscpd-baseline.txt"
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


def cmd_jscpd(root, out, err, selftest=False, write_baseline=False, command=None):
    if selftest:
        return jscpd_selftest(root, out, err)
    return run_jscpd(
        root, out, err, write_baseline, command or ["jscpd"], os.environ.copy()
    )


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
    add("glossary", lambda log: cmd_glossary(root, log, log))
    add("leftover", lambda log: cmd_leftover(root, log, log))
    add("test-env", lambda log: cmd_test_env(root, log, log))
    add(
        "comments",
        lambda log: cmd_comments(root, log, log, base=base),
    )
    if not skip_rust:
        if not no_jscpd:
            add("jscpd", lambda log: cmd_jscpd(root, log, log))
        add("size-budget", lambda log: cmd_size_budget(root, log, log, base=base))
        add("crate-boundaries", lambda log: cmd_crate_boundaries(root, log, log))
        add("notices", lambda log: cmd_notices(root, log, log))
        add("view-colors", lambda log: cmd_view_colors(root, log, log))
        add("wincheck", lambda log: cmd_wincheck(root, log, log, ".", base))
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
        cost = ""
        for (name, _fn), (_rc, log) in zip(checks, results):
            if name == "size-budget":
                cost = "\n".join(
                    line for line in log.splitlines() if line.startswith("Cost:")
                )
        body_text = body_path.read_text(encoding="utf-8")
        env = os.environ.copy()
        env["SIZE_COST"] = cost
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

    def pr(body, env=None):
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_pr_body(root, o, e, body, env or {})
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
    rc, log = pr("## What\nChanged.\n\n## Why\nBecause.\n", {"UI_CHANGED": "1"})
    check("pr-body screens", rc == 1 and "Screens:" in log, log)
    ui = "## What\nChanged.\n\n## Why\nBecause.\n\n## Notes\nScreens: threads\n"
    shot = "https://github.com/user-attachments/assets/12345678-1234-1234-1234-123456789abc"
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

    check("behaviour docs title", beh(["crates/core/src/lib.rs"], "docs: x", "")[0] == 0)
    check("behaviour core code", beh(["crates/core/src/lib.rs"], "fix: x", "")[0] == 1)
    check(
        "behaviour unchanged",
        beh(["crates/core/src/lib.rs"], "fix: x", "Behaviour: unchanged, why\n")[0] == 0,
    )
    check(
        "behaviour doc file",
        beh(["crates/core/src/lib.rs", "docs/behaviour.md"], "feat(scope): x", "")[0] == 0,
    )
    check("behaviour tests", beh(["crates/core/src/foo_test.rs"], "fix: x", "")[0] == 0)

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

    with tempfile.TemporaryDirectory(prefix="check-selftest-size-") as tmp:
        probe = Path(tmp)
        (probe / ".config").mkdir()
        (probe / "crates" / "a" / "src").mkdir(parents=True)
        (probe / ".config" / "size-budget.txt").write_text(
            "target 10\nvendor_ceiling 0\nallow_expect 0\n", encoding="utf-8"
        )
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
            "target 10\nvendor_ceiling 0\nallow_expect 0\ncrates/a/src/lib.rs 0\n",
            encoding="utf-8",
        )
        o = io.StringIO()
        e = io.StringIO()
        rc = cmd_size_budget(probe, o, e)
        check(
            "size-budget cap",
            rc == 1 and "above its ceiling of 0" in e.getvalue(),
            o.getvalue() + e.getvalue(),
        )

    o = io.StringIO()
    e = io.StringIO()
    rc = jscpd_selftest(root, o, e)
    check("jscpd selftest", rc == 0, o.getvalue() + e.getvalue())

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
    p = sub.add_parser("leftover", help="reject TEMP/HACK comments and branch cache saves")
    p = sub.add_parser("test-env", help="check tests read only env vars they set")
    p = sub.add_parser("comments", help="check comment and doc-comment rules")
    p.add_argument("--staged", action="store_true")
    p.add_argument("--counts", action="store_true")
    p.add_argument("--base")
    p = sub.add_parser("jscpd", help="run the copy guard")
    p.add_argument("--selftest", action="store_true")
    p.add_argument("--baseline", action="store_true")
    p.add_argument("tool", nargs=argparse.REMAINDER)
    p = sub.add_parser("size-budget", help="check product Rust line budgets")
    p.add_argument("--base")
    p = sub.add_parser("crate-boundaries", help="check the workspace crate graph")
    p = sub.add_parser("notices", help="check third-party notices match Cargo.lock")
    p = sub.add_parser("view-colors", help="check views use design tokens")
    p.add_argument("--baseline", action="store_true")
    p.add_argument("root", nargs="?", default=".")
    p = sub.add_parser("behaviour", help="check docs/behaviour.md for feat/fix PRs")
    p = sub.add_parser("ui-changed", help="exit 0 when stdin paths touch user-facing UI")
    p = sub.add_parser("pr-body", help="check a pull request body from stdin")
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
        return cmd_glossary(root, out, err)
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
        return cmd_jscpd(root, out, err, args.selftest, args.baseline, cmd or None)
    if command == "size-budget":
        return cmd_size_budget(root, out, err, args.base)
    if command == "crate-boundaries":
        return cmd_crate_boundaries(root, out, err)
    if command == "notices":
        return cmd_notices(root, out, err)
    if command == "view-colors":
        return cmd_view_colors(root, out, err, args.root, args.baseline)
    if command == "behaviour":
        return cmd_behaviour(root, out, err, sys.stdin.read(), os.environ.get("TITLE", ""), os.environ.get("BODY", ""))
    if command == "ui-changed":
        return cmd_ui_changed(root, out, err, sys.stdin.read())
    if command == "pr-body":
        return cmd_pr_body(root, out, err, sys.stdin.read(), os.environ)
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
