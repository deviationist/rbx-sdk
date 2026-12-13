#!/usr/bin/env python3
"""The write-surface guard (part of `make check`).

Rule: no code writes audio files or a master.db, except the reviewed sites
that exist only behind the `write` feature. This fails when non-test Rust
source contains a call that can write, create, rename, truncate, remove or
change the permissions of a file (upstream's writers included: its fixture
builder and its key-tag writer, whose writes happen inside rbl_db), unless
the file and rule are named in the allowlist
(`scripts/write-surface-allowlist.txt`, one reviewed entry per site with the
reason).

Exempt without an entry: `#[cfg(test)]` items (inline test modules and
files pulled in by `#[cfg(test)] mod name;` included) and each crate's
top-level `tests/` folder (integration tests; a folder with a Cargo.toml
beside it). Nothing else: `src/testing*` ships under the `test-support`
feature and is allowlisted like any other site.

Allowlist: `path | rule | count | reason`. The number of matches of that rule
in that file must equal count, so a new write site in an allowlisted file
needs its own reviewed allowlist change.

The `[write]` marker: an entry whose reason starts with `[write]` is a site
that may exist only behind the `write` feature. Its file must compile only
with that feature: the `mod` line that declares it, or one of an ancestor
module's, carries `#[cfg(feature = "write")]` (as its own attribute, not
in a comment). Otherwise the check fails, naming the file.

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

# Upstream's export calls that write (`rbl_export::<name>`), for the
# `upstream_export` rule: `export*` but the root-name reads, `recover`,
# `verify` (it recovers first), the in-place adds, `create_library*`,
# `copy_my_settings`.
EXPORT_WRITES = (
    r"(?:export(?!_root)\w*|recover|verify|add_in_place_to_playlist\w*|create_library\w*"
    r"|copy_my_settings)\b"
)

# `rbl_core::durable`'s writes export uses, for `upstream_export`.
DURABLE_WRITES = r"(?:read_lock|Publication|persist_new|remove_tree)\b"

# rule id -> regex over code with comments and strings blanked.
CALL = r"(?:\s*::\s*<[^;{}]*?>)?\s*\("  # optional turbofish, then the call
RULES = {
    "open_options": r"\bOpenOptions\b|\bFile::options\b",
    "open_flag": r"\.\s*(?:write|create|create_new|append|truncate)\s*\(\s*true\s*\)",
    "open_flags": r"\bOFlags::(?:WRONLY|RDWR|CREATE|TRUNC|APPEND)\b|\bO_(?:WRONLY|RDWR|CREAT|TRUNC|APPEND)\b|\bcustom_flags\s*\(",
    "file_create": r"\bFile::create(?:_new)?\b",
    "fs_write": r"\bfs::write\b",
    "fs_copy": r"\bfs::copy\b",
    "rename": r"\brename" + CALL + r"|\brenameat2?\b",
    "remove": r"\bremove_(?:file|dir|dir_all)\b|\bunlink(?:at)?\b|\brmdir\b",
    "create_dir": r"\bcreate_dir(?:_all)?\b|\bmkdir(?:at)?\b",
    "link": r"\bhard_link\b|\bfs::symlink\b|\bsymlink_(?:file|dir)\b|\bsymlinkat\b|\blinkat\b",
    "permissions": r"\bset_permissions\b|\bchmod(?:at)?\b|\bfchmod(?:at)?\b|\bchown\b|\bfchown(?:at)?\b|\blchown\b",
    "truncate": r"\bset_len\b|\bftruncate\b|\bfallocate\b|\bposix_fallocate\b|\bfs::truncate\b|\blibc::truncate\b",
    "times": r"\bset_modified\b|\bset_times\b|\butimensat\b|\bfutimens\b",
    "xattr_write": r"\b(?:l|f)?(?:set|remove)xattr\b",
    "handle_write": r"\.\s*(?:write_all|write_at|write_all_at|write_vectored)\s*\(|\bpwrite\w*\b|\bio::write\b|\.\s*save_to\w*\s*\(",
    "tempfile": r"\btempfile::(?:tempdir|tempdir_in|tempfile|tempfile_in|Builder|NamedTempFile)\b|\bNamedTempFile\b|\.\s*(?:persist|persist_noclobber)\s*\(|\.\s*keep\s*\(\s*\)",
    "libc": r"\blibc::(?:write|pwrite\w*|open\w*|creat|unlink\w*|rename\w*|truncate|ftruncate|chmod|fchmod\w*|chown|mkdir\w*|rmdir|link\w*|symlink\w*|fallocate|\w*xattr)\b",
    "db_readwrite": r"\bReadWrite\b|\bOpenMode\b(?!\s*::\s*ReadOnly\b)",
    "db_writer": r"\bWriter\b",
    "sqlite": r"\bopen_with_flags\b|\bSQLITE_OPEN_(?:READ_WRITE|CREATE)\b|\.\s*execute(?:_batch)?\s*\(",
    # Upstream's fixture builder makes a new master.db and share/ folder.
    "upstream_fixture": r"\bfixture\s*::\s*(?:build\b|\{[^}]*\bbuild\b)",
    # Upstream's key-tag writer rewrites an audio file (a new file renamed
    # over it); its writes happen inside rbl_db, so the calls are the sites.
    "upstream_key_tag": r"\bkey_tag\s*::\s*(?:(?:write_key|swap_key)\b|\{[^}]*(?:\b(?:write_key|swap_key)\b|\*)|\*)",
    # A call of a key write by any path (the SDK's own, or upstream's
    # imported bare); a `fn` definition of that name is not a call.
    "key_write": r"\b(?:write_key|swap_key)" + CALL,
    # Upstream's export writes, which write to a folder (a USB stick): the
    # export pipeline, recovery (and `verify`, which recovers first), the
    # in-place playlist adds, a new device library, the My Settings copy, a
    # stick's own playlists and grids, its grid write lease, the sync
    # record's and the manifest's writes, the preparation cache's writes;
    # the device crate's eject, format and settings writes; and the durable
    # writes of `rbl_core` export uses (its write lock, the publication,
    # `persist_new`, `remove_tree`). By path or imported (a glob included).
    # The reads beside them (`export_root*`, `verify_databases`,
    # `recovery_pending`, `rbl_devices::list`, `try_read_lease`,
    # `read_lease`, `VolumeIdentity`) are not matched.
    "upstream_export": (
        r"\brbl_export\s*::\s*(?:" + EXPORT_WRITES + r"|\{[^}]*\b(?:" + EXPORT_WRITES
        + r")[^}]*\}|\*)"
        r"|\bdevice_library\s*::\s*(?:apply|write_grid|grid_write_lease)\b"
        r"|\bsync_record\s*::\s*(?:write\b|\{[^}]*\bwrite\b|\*)"
        r"|\bManifest\s*::\s*save(?:_at)?\b|\.\s*save(?:_at)?\s*\("
        r"|\bPreparationCache\s*::\s*(?:prune|invalidate|original|with_converted)\b"
        r"|\.\s*(?:prune|invalidate|with_converted)\s*\("
        r"|\bdurable\s*::\s*(?:" + DURABLE_WRITES + r"|\{[^}]*\b(?:" + DURABLE_WRITES
        + r")[^}]*\}|\*)"
        r"|\brbl_devices\s*::\s*(?:(?:eject|format)\b|\*)"
        r"|\brbl_devices\s*::\s*settings\s*::\s*(?:(?:write|write_changes|edit|recover)\b"
        r"|\{[^}]*\b(?:write|write_changes|edit|recover)\b|\*)"
    ),
    "include": r"\binclude!\s*\(",
    # Statement rules (over whole `use` items); see use_findings().
    "alias": "",
    "glob_fs": "",
    "fs_import": "",
}
RULE_RES = {k: re.compile(v) for k, v in RULES.items() if v}
FN_BEFORE = re.compile(r"\bfn\s+$")
USE_STMT = re.compile(r"\buse\s[^;]*;")
ALIAS_WATCH = re.compile(
    r"\b(?:fs|File|OpenOptions|Writer|OpenMode|ReadWrite|tempfile|rustix|libc|rusqlite|"
    r"key_tag|write_key|swap_key|rbl_export|rbl_devices|device_library|durable|"
    r"remove_\w+|rename\w*|create_dir\w*|copy|write|set_\w+|hard_link|symlink\w*|"
    r"unlink\w*|chmod\w*|fchmod\w*|ftruncate|truncate|persist\w*|\w*xattr)\b"
)
FS_IMPORT = re.compile(
    r"\b(?:write|copy|rename|remove_file|remove_dir|remove_dir_all|create_dir|create_dir_all|"
    r"hard_link|set_permissions|set_len|symlink)\b"
)
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*(?:test\b|all\s*\(\s*test\b)")
CFG_WRITE = re.compile(r'#\s*\[\s*cfg\s*\(\s*feature\s*=\s*"write"\s*\)\s*\]')
ATTR = re.compile(r"#\s*\[[^\]]*\]")
WRITE_MARK = "[write]"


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


def exempt_path(root, rel):
    """Only a crate's own top-level `tests/` folder: the first `tests`
    component, with a Cargo.toml in the folder above it."""
    parts = rel.split("/")
    if "tests" not in parts[:-1]:
        return False
    i = parts.index("tests")
    return os.path.isfile(os.path.join(root, *parts[:i], "Cargo.toml"))


def read_code(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        code = blank(f.read())
    return re.sub(r"\br#(?=[A-Za-z_])", "", code)  # raw identifiers: r#write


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


def use_findings(code):
    out = []
    for m in USE_STMT.finditer(code):
        st = m.group(0)
        if re.search(r"\bas\b", st) and ALIAS_WATCH.search(st):
            out.append((m.start(), "alias", " ".join(st.split())))
        if re.search(r"\bfs\s*::\s*\*|\bfs\s*::\s*\{[^}]*\*", st):
            out.append((m.start(), "glob_fs", " ".join(st.split())))
        if re.search(r"\b(?:fs|rustix)\b", st) and FS_IMPORT.search(st):
            out.append((m.start(), "fs_import", " ".join(st.split())))
    return out


def scan_file(path):
    code = read_code(path)
    spans = test_spans(code)
    hits = []
    for rule, rx in RULE_RES.items():
        for m in rx.finditer(code):
            if rule == "key_write" and FN_BEFORE.search(code[max(0, m.start() - 40):m.start()]):
                continue  # the definition, not a call
            hits.append((m.start(), rule, m.group(0)))
    hits += use_findings(code)
    findings = []
    for pos, rule, text in hits:
        if any(a <= pos < b for a, b in spans):
            continue
        findings.append((code.count("\n", 0, pos) + 1, rule, text.strip()))
    return sorted(findings)


def rust_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        if os.path.abspath(dirpath) == os.path.abspath(root):  # only the root's
            dirnames[:] = [d for d in dirnames if d not in ("target", ".git")]
        dirnames.sort()
        for name in sorted(filenames):
            if name.endswith(".rs"):
                full = os.path.join(dirpath, name)
                yield os.path.relpath(full, root).replace(os.sep, "/"), full


def module_parent(root, rel):
    """The file that declares `rel`'s module and the module's name, or None
    for a crate root (`lib.rs`, `main.rs`) or a file with no declaring file
    beside it."""
    folder, fname = os.path.split(rel)
    if fname in ("lib.rs", "main.rs"):
        return None
    if fname == "mod.rs":
        name, parent = os.path.basename(folder), os.path.dirname(folder)
    else:
        name, parent = fname[:-3], folder
    for candidate in (os.path.join(parent, "mod.rs"), os.path.join(parent, "lib.rs"),
                      os.path.join(parent, "main.rs"), parent + ".rs"):
        if os.path.isfile(os.path.join(root, candidate)):
            return candidate.replace(os.sep, "/"), name
    return None


def gated_decl(source, code, decl):
    """True when one of a `mod` declaration's own attributes is
    `#[cfg(feature = "write")]`. The attributes are found in `code` (comments
    and strings blanked, positions kept) and read from `source`."""
    start = decl.start(1)
    for attr in ATTR.finditer(code[start:decl.end(1)]):
        if CFG_WRITE.fullmatch(source[start + attr.start():start + attr.end()]):
            return True
    return False


def write_gated(root, rel):
    """True when `rel` compiles only with the `write` feature: the `mod`
    line declaring it, or an ancestor's, has `#[cfg(feature = "write")]`
    among its attributes. Every declaration of the name at that level must
    carry it. A file whose declaration is not found is not gated."""
    seen = set()
    while rel not in seen:
        seen.add(rel)
        found = module_parent(root, rel)
        if found is None:
            return False
        parent, name = found
        with open(os.path.join(root, parent), encoding="utf-8", errors="replace") as f:
            source = f.read()
        code = blank(source)
        decl = re.compile(r"((?:#\s*\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?\bmod\s+"
                          + re.escape(name) + r"\s*;")
        decls = list(decl.finditer(code))
        if not decls:
            return False
        if all(gated_decl(source, code, d) for d in decls):
            return True
        rel = parent
    return False


def load_allowlist(path):
    """`path | rule | count | reason` per line; `#` starts a comment. Gives
    the counts by (path, rule) and the reasons by (path, rule)."""
    entries = {}
    reasons = {}
    with open(path, encoding="utf-8") as f:
        for no, raw in enumerate(f, 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            parts = [p.strip() for p in line.split("|", 3)]
            if len(parts) != 4 or not all(parts) or not parts[2].isdigit() or int(parts[2]) < 1:
                raise ValueError(f"{path}:{no}: expected `path | rule | count | reason` (count >= 1)")
            path_, rule, count, _reason = parts
            if rule not in RULES:
                raise ValueError(f"{path}:{no}: unknown rule `{rule}` (known: {', '.join(RULES)})")
            if (path_, rule) in entries:
                raise ValueError(f"{path}:{no}: duplicate entry for {path_} {rule}")
            entries[(path_, rule)] = int(count)
            reasons[(path_, rule)] = _reason
    return entries, reasons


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
        allowed, reasons = load_allowlist(allow_path)
    except ValueError as e:
        print(f"check-write-surface: {e}", file=sys.stderr)
        return 2

    files = dict(rust_files(root))
    test_only = test_only_files(root, sorted(files))
    seen, where = {}, {}
    for rel, full in files.items():
        if exempt_path(root, rel) or rel in test_only:
            continue
        for line, rule, text in scan_file(full):
            seen[(rel, rule)] = seen.get((rel, rule), 0) + 1
            where.setdefault((rel, rule), []).append(f"{rel}:{line}: {rule}: `{text}`")
    bad, stale = [], []
    for key, n in sorted(seen.items()):
        want = allowed.get(key)
        if want is None:
            bad += where[key]
        elif want != n:
            bad.append(
                f"{key[0]}: {key[1]}: {n} match(es), allowlist says {want}; a changed count "
                f"needs a reviewed allowlist change (" + "; ".join(w.split(": ", 1)[0] for w in where[key]) + ")"
            )
    used = {k for k in seen if k in allowed}
    stale = [f"{p} {r}" for (p, r) in sorted(allowed) if (p, r) not in seen]
    marked = sorted({p for (p, r), why in reasons.items() if why.startswith(WRITE_MARK)})
    ungated = [p for p in marked if os.path.isfile(os.path.join(root, p)) and not write_gated(root, p)]

    for b in bad:
        print(f"check-write-surface: not allowlisted: {b}", file=sys.stderr)
    for s in stale:
        print(f"check-write-surface: allowlist entry matches nothing (remove it): {s}", file=sys.stderr)
    for p in ungated:
        print(
            f"check-write-surface: {WRITE_MARK} site in a file that builds without the write "
            f"feature: {p} (no #[cfg(feature = \"write\")] on its mod line or an ancestor's)",
            file=sys.stderr,
        )
    if bad:
        print(
            "check-write-surface: no code writes audio files or a master.db; a new write site "
            "needs a reviewed entry in scripts/write-surface-allowlist.txt",
            file=sys.stderr,
        )
    if bad or stale or ungated:
        return 1
    print(
        f"check-write-surface: ok ({len(used)} allowlisted site rules, {len(marked)} "
        f"{WRITE_MARK} file(s) behind the write feature, no other write calls)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
