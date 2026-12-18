#!/usr/bin/env python3
"""Find cfg(unix) slips that a Mac build cannot see.

Usage:
  python3 -I scripts/wincheck.py <repo> <base>   check every .rs file the diff <base>...HEAD touches
  python3 -I scripts/wincheck.py --selftest      run the cases in scripts/wincheck-cases/

Findings, each a Windows `-D warnings` error:
  1. a fn or import gated #[cfg(unix)] (with no non-unix twin of the same name) used by ungated code:
     Windows cannot find the name;
  2. an ungated import whose name only gated fns use: Windows warns `unused import`;
  3. an ungated private helper fn (not a test) whose every caller in the file is gated: dead code
     on Windows. A `pub` fn, and every fn of a file with child modules, is skipped, since other
     files may call it.
  4. the same across the crate: a `pub(crate)`/`pub(super)` fn, or its `pub(crate) use`
     re-export, not gated to unix, whose every user in the crate is unix-only code (a cfg(unix) fn,
     or a file under a cfg(unix) `mod`). Runs for every crate the diff touches, on all its files,
     because the slip can be a caller deleted in a file far from the item.
A whole `mod` or `impl` under #[cfg(unix)] counts as gated. Strings, `//` comments and `/* */`
blocks are ignored.
Heuristic: it reads attributes, braces and names; it is not a Rust parser. Windows CI decides.
"""
import os
import re
import subprocess
import sys

FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)")
USE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+(.+?);", re.S)
BLOCK = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:mod|impl)\b[^;]*\{\s*$")
MOD_DECL = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
WORD = re.compile(r"[A-Za-z_]\w*")
CASES = "scripts/wincheck-cases/"  # its own fixtures, deliberately wrong: not code the build sees


def strip_strings(line):
    """Drop string literals so a word inside one is not a use."""
    line = re.sub(r'r#*"[^"]*"#*', '""', line)
    line = re.sub(r'"(?:\\.|[^"\\])*"', '""', line)
    return re.sub(r"'(?:\\.|[^'\\])'", "''", line)


def strip(line):
    """Drop string literals and // comments so a word inside them is not a use."""
    return strip_strings(line).split("//", 1)[0]


def source_lines(path):
    """The file's lines without strings or block comments, keeping the line count."""
    out, in_block = [], False
    for line in open(path, encoding="utf-8").read().split("\n"):
        line = strip_strings(line)
        if in_block:
            end = line.find("*/")
            if end < 0:
                out.append("")
                continue
            line, in_block = line[end + 2 :], False
        while (start := line.find("/*")) >= 0:
            end = line.find("*/", start + 2)
            if end < 0:
                line, in_block = line[:start], True
                break
            line = line[:start] + line[end + 2 :]
        out.append(line)
    return out


def cfg_of(attrs):
    """'unix' when gated to unix, 'other' when gated to anything else, None when ungated."""
    text = " ".join(a for a in attrs if "cfg(" in a)
    if "not(unix)" not in text and "any(" not in text and re.search(r"cfg\((?:all\()?[^)]*\bunix\b", text):
        return "unix"
    if re.search(r"cfg\((?!test\b)", text):
        return "other"
    return None


def use_names(body):
    body = re.sub(r"\s+", " ", body)
    inner = re.search(r"\{(.*)\}", body)
    parts = inner.group(1).split(",") if inner else [body]
    names = []
    for p in parts:
        p = p.strip()
        if not p or p.endswith("*"):
            continue
        if " as " in p:
            p = p.split(" as ")[1]
        p = p.split("::")[-1].strip().strip("{}").strip()
        if p and p != "self" and re.fullmatch(r"\w+", p):
            names.append(p)
    return names


def items(lines):
    """Return items: dicts with kind (fn/use), names, cfg (unix/other/None), start, end."""
    out = []
    gated_until = []  # stack of (end_line, cfg) for gated mod/impl blocks
    depth = 0
    i = 0
    n = len(lines)
    while i < n:
        attrs = []
        j = i
        while j < n and lines[j].strip().startswith("#["):
            attrs.append(lines[j])
            j += 1
        if j >= n:
            break
        text = strip(lines[j])
        cfg = cfg_of(attrs)
        while gated_until and depth < gated_until[-1][0]:
            gated_until.pop()
        outer = gated_until[-1][1] if gated_until else None
        cfg = cfg or outer
        if BLOCK.match(text) and cfg:
            gated_until.append((depth + 1, cfg))
        if USE.match(text) or (text.lstrip().startswith(("use ", "pub use ", "pub(")) and " use " in f" {text} " and ";" not in text):
            k = j
            buf = text
            while ";" not in buf and k + 1 < n:
                k += 1
                buf += strip(lines[k])
            m = USE.match(buf)
            if m:
                local = re.match(r"^\s*pub\((?:crate|super|in [^)]*)\)", text) is not None
                out.append({"kind": "use", "names": use_names(m.group(1)), "cfg": cfg, "start": j, "end": k,
                            "local": local})
                for line in lines[i : k + 1]:
                    depth += strip(line).count("{") - strip(line).count("}")
                i = k + 1
                continue
        m = FN.match(text)
        if m:
            k = j
            started = False
            d = 0
            while k < n:
                line_k = strip(lines[k])
                if not started and ";" in line_k and "{" not in line_k.split(";")[0]:
                    break
                d += line_k.count("{") - line_k.count("}")
                if "{" in line_k:
                    started = True
                if started and d <= 0:
                    break
                k += 1
            k = min(k, n - 1)
            test = any(re.search(r"\btest\b", a) and "cfg(test)" not in a for a in attrs)
            public = re.match(r"^\s*pub\b", text) is not None
            local = re.match(r"^\s*pub\((?:crate|super|in [^)]*)\)", text) is not None
            out.append({"kind": "fn", "names": [m.group(1)], "cfg": cfg, "start": j, "end": k,
                        "test": test, "pub": public, "local": local})
            i = k + 1
            continue
        for line in lines[i : j + 1]:
            depth += strip(line).count("{") - strip(line).count("}")
        i = j + 1
    return out


def used(name, text):
    """A use of `name` as code: a call, a path, a macro, or a capitalised type word."""
    if name[:1].isupper():
        return re.search(r"(?<![\w.:])" + re.escape(name) + r"\b", text) is not None
    return re.search(r"(?<![\w.:])" + re.escape(name) + r"\s*(?:\(|::|!|<)", text) is not None


def any_use(name, text):
    """A use of `name` anywhere in the crate; a method is called as `x.name(`, so a dot counts."""
    return re.search(r"(?<!\w)" + re.escape(name) + r"\s*(?:\(|::|!|<)", text) is not None


def code_text(lines, start, end):
    """The item's text without strings, comments, and any statement gated by its own cfg(unix)."""
    out, skip = [], False
    for line in lines[start : end + 1]:
        if line.strip().startswith("#[") and "cfg(unix)" in line:
            skip = True
            continue
        if skip:
            skip = not line.rstrip().endswith((";", "}", ","))
            continue
        out.append(strip(line))
    return "\n".join(out)


def load(path):
    """The file's items, the words in each fn, its module-level text, and whether it has child mods."""
    try:
        lines = source_lines(path)
    except OSError:
        return None
    found = items(lines)
    fns = [it for it in found if it["kind"] == "fn"]
    for it in fns:
        it["text"] = code_text(lines, it["start"], it["end"])
        it["words"] = set(WORD.findall(it["text"]))
    inside = set()
    for it in found:
        inside.update(range(it["start"], it["end"] + 1))
    return {
        "found": found,
        "fns": fns,
        "loose": code_text([l if i not in inside else "" for i, l in enumerate(lines)], 0, len(lines) - 1),
        "has_children": any(MOD_DECL.match(l) for l in lines),
    }


def by_word(fns):
    """word -> the fns whose text contains it, in line order."""
    index = {}
    for it in fns:
        for w in it["words"]:
            index.setdefault(w, []).append(it)
    return index


def check(path, label=None):
    label = label or path
    file = load(path)
    if file is None:
        return []
    found, fns = file["found"], file["fns"]
    index = by_word(fns)
    unix_names, other_names = {}, set()
    for it in found:
        for nm in it["names"]:
            if it["cfg"] == "unix":
                unix_names.setdefault(nm, (it["kind"], it["start"] + 1))
            else:
                other_names.add(nm)  # a non-unix twin, or an ungated fn or import of the same name
    only_unix = {nm: v for nm, v in unix_names.items() if nm not in other_names}
    out = []
    for it in fns:
        if it["cfg"]:
            continue
        for nm, (kind, at) in only_unix.items():
            if nm not in it["words"]:
                continue
            body = it["text"].split("\n", 1)[-1] if nm == it["names"][0] else it["text"]
            if used(nm, body):
                out.append(f"{label}:{it['start'] + 1}: ungated fn {it['names'][0]} uses {nm}, gated cfg(unix) ({kind}) at line {at}")
    for it in found:
        if it["kind"] != "use" or it["cfg"]:
            continue
        for nm in it["names"]:
            users = [f for f in index.get(nm, ()) if used(nm, f["text"])]
            if users and all(f["cfg"] == "unix" for f in users) and not used(nm, file["loose"]):
                out.append(f"{label}:{it['start'] + 1}: ungated import {nm} is used only by cfg(unix) fns ({', '.join(f['names'][0] for f in users[:3])})")
    # A file with child modules (`mod name;`) lends its private fns to them; this file alone
    # cannot see those callers, so check 3 skips it.
    if file["has_children"]:
        return out
    for it in fns:
        if it["cfg"] or it["test"] or it["pub"]:
            continue
        nm = it["names"][0]
        if nm in unix_names:
            continue  # a cfg(unix) twin of the same name
        callers = [f for f in index.get(nm, ()) if f is not it and f["names"][0] != nm and used(nm, f["text"])]
        if callers and all(f["cfg"] == "unix" for f in callers) and not used(nm, file["loose"]):
            out.append(f"{label}:{it['start'] + 1}: ungated helper fn {nm} is called only by cfg(unix) fns ({', '.join(f['names'][0] for f in callers[:3])})")
    return out


def crate_files(src):
    """Every .rs file reached from lib.rs/main.rs by `mod x;`, with 'unix' when a cfg(unix) mod gates it."""
    gates = {}

    def walk(path, own_dir, gate):
        if path in gates or not os.path.exists(path):
            return
        gates[path] = gate
        lines = source_lines(path)
        for i, line in enumerate(lines):
            m = MOD_DECL.match(strip(line))
            if not m:
                continue
            attrs, j = [], i - 1
            while j >= 0 and lines[j].strip().startswith("#["):
                attrs.append(lines[j])
                j -= 1
            if any("path =" in a or "path=" in a for a in attrs):
                continue
            child_gate = gate or cfg_of(attrs)
            name = m.group(1)
            for cand in (os.path.join(own_dir, name + ".rs"), os.path.join(own_dir, name, "mod.rs")):
                if os.path.exists(cand):
                    sub = os.path.join(own_dir, name)
                    walk(cand, sub, child_gate)
                    break

    for root in ("lib.rs", "main.rs"):
        walk(os.path.join(src, root), src, None)
    return gates


def crate_check(src, label_root):
    """Check 4: crate-visible fns and re-exports whose every user is unix-only."""
    data, fns_by_word, loose_by_word = {}, {}, {}
    for path, gate in crate_files(src).items():
        file = load(path)
        if file is None:
            continue
        file["gate"] = gate
        data[path] = file
        for it in file["fns"]:
            for w in it["words"]:
                fns_by_word.setdefault(w, []).append((path, it))
        for w in set(WORD.findall(file["loose"])):
            loose_by_word.setdefault(w, set()).add(path)
    out = []
    for path, file in data.items():
        if file["gate"] == "unix":
            continue
        for it in file["found"]:
            if not it.get("local") or it["cfg"] == "unix" or it.get("test"):
                continue
            for nm in it["names"]:
                users, plain = [], False
                for other, f in fns_by_word.get(nm, ()):
                    if other == path and f is it:
                        continue
                    text = f["text"].split("\n", 1)[-1] if f["names"][0] == nm else f["text"]
                    if any_use(nm, text):
                        if data[other]["gate"] == "unix" or f["cfg"] == "unix":
                            users.append(f"{os.path.relpath(other, label_root)}:{f['names'][0]}")
                        else:
                            plain = True
                            break
                if users and not plain and not any(
                    any_use(nm, data[p]["loose"]) for p in loose_by_word.get(nm, ()) if data[p]["gate"] != "unix"
                ):
                    out.append(f"{os.path.relpath(path, label_root)}:{it['start'] + 1}: crate-visible {it['kind']} {nm} "
                               f"is used only by unix-only code ({', '.join(users[:3])})")
    return out


def selftest():
    here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "wincheck-cases")
    files = os.path.join(here, "crates")
    ok = True
    for name in sorted(os.listdir(here)):
        if not name.endswith(".rs"):
            continue
        # A case name starts with 0__ (the file is clean) or P__ (a real slip: at least one finding).
        want_any = name.startswith("P__")
        got = check(os.path.join(here, name), name)
        good = bool(got) == want_any
        ok &= good
        print(f"{'ok' if good else 'FAIL'} {name}: {len(got)} findings")
        for g in got[: 3 if good else len(got)]:
            print("   ", g)
    for name in sorted(os.listdir(files)) if os.path.isdir(files) else []:
        got = crate_check(os.path.join(files, name, "src"), os.path.join(files, name))
        good = bool(got) == name.startswith("P__")
        ok &= good
        print(f"{'ok' if good else 'FAIL'} crate {name}: {len(got)} findings")
        for g in got[:3]:
            print("   ", g)
    sys.exit(0 if ok else 1)


def run(repo, base, out=None):
    out = out or sys.stdout
    files = subprocess.run(
        ["git", "-C", repo, "diff", "--name-only", "--diff-filter=d", f"{base}...HEAD", "--", "*.rs"],
        capture_output=True, text=True, check=True,
    ).stdout.split()
    files = [f for f in files if not f.startswith(CASES)]
    problems = []
    for f in files:
        problems += check(f"{repo}/{f}", f)
    srcs = set()
    for f in files:
        d = os.path.dirname(f"{repo}/{f}")
        while d.startswith(repo) and not os.path.exists(os.path.join(d, "Cargo.toml")):
            d = os.path.dirname(d)
        if os.path.exists(os.path.join(d, "src")):
            srcs.add(os.path.join(d, "src"))
    for src in sorted(srcs):
        problems += crate_check(src, repo)
    for p in problems:
        print(p, file=out)
    print(f"wincheck: {len(files)} files, {len(problems)} findings", file=out)
    return 1 if problems else 0


def main():
    if sys.argv[1:] == ["--selftest"]:
        selftest()
    if len(sys.argv) != 3:
        sys.exit("usage: wincheck.py <repo> <base> | --selftest")
    sys.exit(run(sys.argv[1], sys.argv[2]))


if __name__ == "__main__":
    main()
