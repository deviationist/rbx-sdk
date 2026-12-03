#!/usr/bin/env python3
"""Keep private-setup details out of the files a commit would contain.

Offline, standard library only. It checks the tracked files only
(`git ls-files`): an untracked scratch file never fails it. Add a file to the
index to have it checked.

    public-check.py [--repo <dir>] [--allowlist <file>]

Exit 0 clean, 1 findings, 2 usage. One line per finding:

    <rule> <path>:<line> <detail>

Rules: manifest-source, lock-source, home-path, private-ip, sensitive-file,
licence. The rules are generic: no host, domain, person or real path is
named here. Exceptions live in an allowlist, one per line:

    path glob | rule | reason

A reason is required, and an entry that matches no finding fails (so the
list cannot rot).
"""
import argparse
import fnmatch
import ipaddress
import os
import posixpath
import re
import subprocess
import sys

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
LICENCE_ID = "GPL-2.0-or-later"
LICENCE_SENTENCE = (
    "GNU General Public License as published by the Free Software "
    "Foundation; either version 2 of the License, or (at your option) "
    "any later version."
)

AUDIO = {"mp3", "m4a", "mp4", "aac", "flac", "wav", "aif", "aiff", "ogg", "opus"}
SENSITIVE_GLOBS = [
    "*.pem", "*.key", "*.p12", "*.pfx", "id_rsa*", "id_ed25519*", "id_ecdsa*",
    "*.db", "*.sqlite*", "*.db-wal", "*.db-shm", "master.db*",
]

HOME_RES = [
    # Split so that this file does not match its own rule.
    re.compile(r"(?<![\w.\-~])/ho" r"me/[A-Za-z0-9_][\w.\-]*(?![\w.\-])"),
    re.compile(r"(?<![\w.\-~])/Us" r"ers/[A-Za-z0-9_][\w.\-]*(?![\w.\-])"),
    re.compile(r"(?<![\w.\-~])/ro" r"ot/"),
    re.compile(r"[A-Za-z]:\\Us" r"ers\\[A-Za-z0-9_][\w.\-]*\\"),
]
IPV4_RE = re.compile(r"(?<![\w.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\w]|\.\d)")
IPV6_RE = re.compile(
    r"(?<![0-9A-Fa-f:.])f[cd][0-9a-f]{2}:(?:[0-9a-f]{0,4}:){1,6}[0-9a-f]{0,4}(?![0-9A-Fa-f:])",
    re.IGNORECASE,
)
PRIVATE_NETS = [ipaddress.ip_network((ipaddress.IPv4Address(a), bits)) for a, bits in (
    (10 << 24, 8), ((172 << 24) | (16 << 16), 12), ((192 << 24) | (168 << 16), 16),
    ((100 << 24) | (64 << 16), 10), ((169 << 24) | (254 << 16), 16))]

GIT_VAL_RE = re.compile(r'(?<![\w-])git\s*=\s*"([^"]*)"')
PATH_VAL_RE = re.compile(r'(?<![\w-])path\s*=\s*"([^"]*)"')
SOURCE_RE = re.compile(r'^\s*source\s*=\s*"([^"]*)"')
LICENSE_RE = re.compile(r'^\s*license\s*=\s*"([^"]*)"')
LICENSE_WS_RE = re.compile(r'^\s*license\.workspace\s*=\s*true')


def strip_comment(line):
    """Cut a TOML line at a `#` that is outside quotes."""
    q = None
    for i, c in enumerate(line):
        if q:
            if c == q:
                q = None
        elif c in "\"'":
            q = c
        elif c == "#":
            return line[:i]
    return line


class Findings:
    def __init__(self):
        self.items = []  # (rule, path, line, detail)

    def add(self, rule, path, line, detail):
        self.items.append((rule, path, line, detail))


def list_files(repo):
    try:
        out = subprocess.run(
            ["git", "-C", repo, "ls-files", "-z"],
            check=True, capture_output=True,
        ).stdout
    except (OSError, subprocess.CalledProcessError) as e:
        raise SystemExit(f"public-check: cannot list files in {repo}: {e}") from None
    return sorted({p for p in out.decode("utf-8", "surrogateescape").split("\0") if p})


def read_text(full):
    """The file's lines, or None for a binary, missing or unreadable file."""
    try:
        if os.path.islink(full) or not os.path.isfile(full):
            return None
        with open(full, "rb") as fh:
            data = fh.read()
    except OSError:
        return None
    if b"\0" in data[:8192]:
        return None
    return data.decode("utf-8", "replace").splitlines()


def check_paths(path, f):
    base = posixpath.basename(path)
    ext = base.rsplit(".", 1)[-1].lower() if "." in base else ""
    hit = None
    if base == ".env" or base.endswith(".env") or (
            base.startswith(".env.") and base not in (".env.example", ".env.sample")):
        hit = "environment file"
    elif any(fnmatch.fnmatchcase(base, g) for g in SENSITIVE_GLOBS):
        hit = "key, certificate or database file"
    elif ext in AUDIO:
        hit = "audio file"
    elif base == "CLAUDE.local.md" or path.startswith(".claude/agents/") or path.startswith(".crew/") \
            or "/.claude/agents/" in path or "/.crew/" in path:
        hit = "local agent file"
    if hit:
        f.add("sensitive-file", path, 0, hit)


def check_text(path, lines, f):
    for n, line in enumerate(lines, 1):
        for rx in HOME_RES:
            m = rx.search(line)
            if m:
                f.add("home-path", path, n, "home-directory path")
                break
        for m in IPV4_RE.finditer(line):
            octets = [int(x) for x in m.groups()]
            if any(len(g) > 1 and g[0] == "0" for g in m.groups()) or max(octets) > 255:
                continue
            ip = ipaddress.ip_address(".".join(str(o) for o in octets))
            if any(ip in net for net in PRIVATE_NETS):
                f.add("private-ip", path, n, "private or internal IPv4 address")
                break
        else:
            if IPV6_RE.search(line):
                f.add("private-ip", path, n, "private IPv6 address (unique-local)")


def is_cargo_config(path):
    return posixpath.basename(path) in ("config", "config.toml") and \
        posixpath.basename(posixpath.dirname(path)) == ".cargo"


def check_manifest(path, lines, f):
    is_cargo_cfg = is_cargo_config(path)
    here = posixpath.dirname(path)
    for n, raw in enumerate(lines, 1):
        line = strip_comment(raw)
        if not line.strip():
            continue
        for m in GIT_VAL_RE.finditer(line):
            if not m.group(1).startswith("https://"):
                f.add("manifest-source", path, n, "git source is not https://")
        for tok in ("ssh://", "git@", "file://"):
            if tok in line:
                f.add("manifest-source", path, n, f"{tok} in a manifest")
        for m in PATH_VAL_RE.finditer(line):
            val = m.group(1)
            # In .cargo/config.toml a relative path is relative to the folder
            # that holds `.cargo`, not to `.cargo` itself.
            base = posixpath.dirname(here) if is_cargo_cfg else here
            if val.startswith("/") or re.match(r"^[A-Za-z]:[\\/]", val) or val.startswith("~"):
                f.add("manifest-source", path, n, "path = is absolute")
                continue
            joined = posixpath.normpath(posixpath.join(base, val))
            if joined == ".." or joined.startswith("../"):
                f.add("manifest-source", path, n, "path = leaves the repo")
        if is_cargo_cfg and re.match(r"^\s*\[\s*(patch|source)\b", line):
            f.add("manifest-source", path, n, "[patch] or [source] table in .cargo/config.toml")


def check_lock(path, lines, f):
    for n, raw in enumerate(lines, 1):
        m = SOURCE_RE.match(raw)
        if m and m.group(1) != CRATES_IO and not m.group(1).startswith("git+https://"):
            f.add("lock-source", path, n, "source is neither crates.io nor git+https://")


def check_licence(files, root_lines, f, repo):
    # COPYRIGHT with the "or later" sentence.
    cr = root_lines("COPYRIGHT")
    if cr is None:
        f.add("licence", "COPYRIGHT", 0, "file is missing")
    elif LICENCE_SENTENCE not in " ".join(" ".join(cr).split()):
        f.add("licence", "COPYRIGHT", 0, 'missing the "or later" sentence')
    ws_ok = False
    uses_ws = []
    for p in files:
        if posixpath.basename(p) != "Cargo.toml":
            continue
        lines = root_lines(p)
        if lines is None:
            continue
        for n, raw in enumerate(lines, 1):
            line = strip_comment(raw)
            m = LICENSE_RE.match(line)
            if m:
                if m.group(1) != LICENCE_ID:
                    f.add("licence", p, n, f"license is not {LICENCE_ID}")
                elif p == "Cargo.toml":
                    ws_ok = True
            elif LICENSE_WS_RE.match(line):
                uses_ws.append((p, n))
    for p, n in uses_ws:
        if not ws_ok:
            f.add("licence", p, n, f"license.workspace does not resolve to {LICENCE_ID}")


def load_allowlist(path, explicit):
    entries, errors = [], []
    if not os.path.exists(path):
        if explicit:
            raise SystemExit(f"public-check: allowlist not found: {path}")
        return entries, errors
    with open(path, encoding="utf-8") as fh:
        for n, raw in enumerate(fh, 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            parts = [p.strip() for p in line.split("|", 2)]
            if len(parts) != 3 or not all(parts):
                errors.append(f"allowlist {path}:{n} needs `path glob | rule | reason`, all three non-empty")
                continue
            entries.append([parts[0], parts[1], parts[2], n, False])
    return entries, errors


def main(argv):
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description="Keep private-setup details out of a repo.")
    ap.add_argument("--repo", default=os.path.dirname(os.path.dirname(here)))
    ap.add_argument("--allowlist")
    try:
        args = ap.parse_args(argv)
    except SystemExit as e:
        return 2 if e.code else 0
    repo = os.path.abspath(args.repo)
    if not os.path.isdir(repo):
        print(f"public-check: not a directory: {repo}", file=sys.stderr)
        return 2
    explicit = args.allowlist is not None
    al_path = args.allowlist or os.path.join(repo, "scripts", "publish", "allowlist.txt")
    try:
        entries, errors = load_allowlist(al_path, explicit)
        files = list_files(repo)
    except SystemExit as e:
        print(e, file=sys.stderr)
        return 2

    cache = {}

    def lines_of(p):
        if p not in cache:
            cache[p] = read_text(os.path.join(repo, p))
        return cache[p]

    f = Findings()
    for p in files:
        check_paths(p, f)
        lines = lines_of(p)
        if lines is None:
            continue
        check_text(p, lines, f)
        base = posixpath.basename(p)
        if base == "Cargo.toml" or is_cargo_config(p):
            check_manifest(p, lines, f)
        if base == "Cargo.lock":
            check_lock(p, lines, f)
    check_licence(files, lines_of, f, repo)

    out = []
    for rule, path, line, detail in f.items:
        hit = False
        for e in entries:
            if e[1] == rule and fnmatch.fnmatchcase(path, e[0]):
                e[4] = True
                hit = True
        if not hit:
            out.append(f"{rule} {path}:{line} {detail}")
    for e in entries:
        if not e[4]:
            errors.append(f"allowlist {al_path}:{e[3]} matches no finding (stale): {e[0]} | {e[1]}")
    for line in out + errors:
        print(line)
    return 1 if (out or errors) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
