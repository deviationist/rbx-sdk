#!/usr/bin/env python3
"""The write-surface guard (part of `make check`).

Rule: no code writes audio files or a master.db. This fails when non-test
Rust source contains a call that can write, create, rename, truncate, remove
or change the permissions of a file, unless the file and rule are named in
the allowlist (`scripts/write-surface-allowlist.txt`, one reviewed entry per
site with the reason).

Exempt without an entry: `#[cfg(test)]` items (inline test modules and
files pulled in by `#[cfg(test)] mod name;` included), any `tests/` folder, `src/testing/` and `src/testing.rs`.

Usage: check-write-surface.py [--root DIR] [--allowlist FILE]
Exit: 0 clean, 1 findings or a stale allowlist entry, 2 usage or allowlist
missing or malformed.

Standard library only. The scan is textual (comments and string contents are
blanked first), so it is a tripwire for review, not a proof.
"""
import argparse
import os
import re
import sys

# rule id -> regex over code with comments and strings blanked.
RULES = {
    "open_options": r"\bOpenOptions\b|\bFile::options\b",
    "open_flag": r"\.\s*(?:write|create|create_new|append|truncate)\s*\(\s*true\s*\)",
    "file_create": r"\bFile::create(?:_new)?\b",
    "fs_write": r"\bfs::write\b",
    "fs_copy": r"\bfs::copy\b",
    "rename": r"\brename\s*\(|\brenameat2?\b",
    "remove": r"\bremove_(?:file|dir|dir_all)\b|\bunlink(?:at)?\b|\brmdir\b",
    "create_dir": r"\bcreate_dir(?:_all)?\b|\bmkdir(?:at)?\b",
    "link": r"\bhard_link\b|\bfs::symlink\b|\bsymlink_(?:file|dir)\b",
    "permissions": r"\bset_permissions\b|\bchmod\b|\bfchmod(?:at)?\b|\bchown\b|\bfchown\b",
    "truncate": r"\bset_len\b|\bftruncate\b",
    "times": r"\bset_modified\b|\bset_times\b|\butimensat\b|\bfutimens\b",
    "tempfile": r"\btempfile::(?:tempdir|tempdir_in|tempfile|tempfile_in|Builder|NamedTempFile)\b|\bNamedTempFile\b|\.persist\s*\(",
    "db_readwrite": r"\bOpenMode::ReadWrite\b",
    "db_writer": r"\bWriter::",
}
RULE_RES = {k: re.compile(v) for k, v in RULES.items()}
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*(?:test\b|all\s*\(\s*test\b)")


def blank(src):
    """Replace comments and the insides of string and char literals with
    spaces (newlines kept), so patterns and braces in them are ignored."""
    out = []
    i, n = 0, len(src)

    def fill(a, b):
        out.append("".join(c if c == "\n" else " " for c in src[a:b]))

    while i < n:
        c = src[i]
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            fill(i, j)
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if src[j:j + 2] == "/*":
                    depth, j = depth + 1, j + 2
                elif src[j:j + 2] == "*/":
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            fill(i, j)
            i = j
        elif c == "r" and re.match(r"r#*\"", src[i:i + 20]) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            m = re.match(r"r(#*)\"", src[i:])
            hashes = m.group(1)
            end = src.find('"' + hashes, i + len(m.group(0)))
            j = n if end < 0 else end + 1 + len(hashes)
            out.append(src[i:i + len(m.group(0))])
            fill(i + len(m.group(0)), j)
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(j + 1, n)
            out.append('"')
            fill(i + 1, j)
            i = j
        elif c == "'":
            m = re.match(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'", src[i:i + 14])
            if m:
                fill(i, i + len(m.group(0)))
                i += len(m.group(0))
            else:
                out.append(c)  # a lifetime
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def test_spans(code):
    """Character ranges of items under `#[cfg(test)]`: from the attribute to
    the item's closing brace, or its `;` when it has no body."""
    spans = []
    for m in CFG_TEST.finditer(code):
        start = m.start()
        # the end of the attribute itself: its closing bracket
        depth, i = 0, start
        while i < len(code):
            if code[i] == "[":
                depth += 1
            elif code[i] == "]":
                depth -= 1
                if depth == 0:
                    break
            i += 1
        i += 1
        # more attributes may follow; then the item up to `;` or a balanced {}
        paren = 0
        while i < len(code):
            c = code[i]
            if c in "([":
                paren += 1
            elif c in ")]":
                paren -= 1
            elif c == ";" and paren == 0:
                i += 1
                break
            elif c == "{" and paren == 0:
                depth = 0
                while i < len(code):
                    if code[i] == "{":
                        depth += 1
                    elif code[i] == "}":
                        depth -= 1
                        if depth == 0:
                            break
                    i += 1
                i += 1
                break
            i += 1
        spans.append((start, i))
    return spans


def exempt_path(rel):
    parts = rel.split("/")
    return (
        "tests" in parts[:-1]
        or "/src/testing/" in "/" + rel
        or rel.endswith("/src/testing.rs")
    )


def read_code(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return blank(f.read())


def test_only_files(root, rels):
    """Files that a `#[cfg(test)] mod name;` declaration pulls in (`name.rs`,
    `name/mod.rs`, and what lives under `name/`), found from their parent."""
    out = set()
    decl = re.compile(r"\bmod\s+(\w+)\s*;")
    for rel in rels:
        code = read_code(os.path.join(root, rel))
        folder, fname = os.path.split(rel)
        stem = fname[:-3]
        base = folder if fname in ("lib.rs", "main.rs", "mod.rs") else os.path.join(folder, stem)
        for a, b in test_spans(code):
            for m in decl.finditer(code[a:b]):
                name = m.group(1)
                out.add(os.path.join(base, name + ".rs").replace(os.sep, "/"))
                out.add(os.path.join(base, name, "mod.rs").replace(os.sep, "/"))
                prefix = os.path.join(base, name).replace(os.sep, "/") + "/"
                out.update(r for r in rels if r.startswith(prefix))
    return out


def scan_file(path):
    code = read_code(path)
    spans = test_spans(code)
    findings = []
    for rule, rx in RULE_RES.items():
        for m in rx.finditer(code):
            if any(a <= m.start() < b for a, b in spans):
                continue
            line = code.count("\n", 0, m.start()) + 1
            findings.append((line, rule, m.group(0).strip()))
    return sorted(findings)


def rust_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in ("target", ".git") and not d.startswith("."))
        for name in sorted(filenames):
            if name.endswith(".rs"):
                full = os.path.join(dirpath, name)
                yield os.path.relpath(full, root).replace(os.sep, "/"), full


def load_allowlist(path):
    """`path | rule[, rule] | reason` per line; `#` starts a comment."""
    entries = {}
    with open(path, encoding="utf-8") as f:
        for no, raw in enumerate(f, 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            parts = [p.strip() for p in line.split("|", 2)]
            if len(parts) != 3 or not all(parts):
                raise ValueError(f"{path}:{no}: expected `path | rule[, rule] | reason`")
            rules = [r.strip() for r in parts[1].split(",")]
            for r in rules:
                if r not in RULES:
                    raise ValueError(f"{path}:{no}: unknown rule `{r}` (known: {', '.join(RULES)})")
                if (parts[0], r) in entries:
                    raise ValueError(f"{path}:{no}: duplicate entry for {parts[0]} {r}")
                entries[(parts[0], r)] = no
    return entries


def main(argv):
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", default=os.path.dirname(here))
    ap.add_argument("--allowlist")
    args = ap.parse_args(argv)
    root = os.path.abspath(args.root)
    allow_path = args.allowlist or os.path.join(root, "scripts", "write-surface-allowlist.txt")
    if not os.path.isfile(allow_path):
        print(f"check-write-surface: allowlist file missing: {allow_path}", file=sys.stderr)
        return 2
    try:
        allowed = load_allowlist(allow_path)
    except ValueError as e:
        print(f"check-write-surface: {e}", file=sys.stderr)
        return 2

    files = dict(rust_files(root))
    test_only = test_only_files(root, sorted(files))
    used, bad = set(), []
    for rel, full in files.items():
        if exempt_path(rel) or rel in test_only:
            continue
        for line, rule, text in scan_file(full):
            if (rel, rule) in allowed:
                used.add((rel, rule))
            else:
                bad.append(f"{rel}:{line}: {rule}: `{text}`")
    stale = [f"{p} {r}" for (p, r) in sorted(allowed) if (p, r) not in used]

    for b in bad:
        print(f"check-write-surface: not allowlisted: {b}", file=sys.stderr)
    for s in stale:
        print(f"check-write-surface: allowlist entry matches nothing (remove it): {s}", file=sys.stderr)
    if bad:
        print(
            "check-write-surface: no code writes audio files or a master.db; a new write site "
            "needs a reviewed entry in scripts/write-surface-allowlist.txt",
            file=sys.stderr,
        )
    if bad or stale:
        return 1
    print(f"check-write-surface: ok ({len(used)} allowlisted site rules, no other write calls)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
