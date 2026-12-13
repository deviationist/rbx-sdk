# shellcheck shell=bash
# Cases for scripts/testcopy/ (sourced by run.sh): the sandbox's guards and
# the scripts' own, with a stub tool. Each run goes through the real setpriv
# and Landlock; the cases fail (they do not skip) without them. The whole
# chain with the real tool is tools/rbx-addtrack/tests/acceptance.rs.

TCS="$SCRIPTS/testcopy"

# tc_world: $T/tc with a root, protected stand-ins, a source and a stub tool
# whose behaviour the files in $T/tc/ctl set.
tc_world() {
  TC="$T/tc"
  mkdir -p "$TC/state/root" "$TC/live/share" "$TC/music" "$TC/frozen" "$TC/ctl" "$TC/nosetpriv" "$TC/fakebin"
  TCR="$TC/state/root"
  printf 'not a real database\n' >"$TC/frozen/master.db"
  cat >"$TC/tool" <<EOF
#!/usr/bin/env python3
import hashlib, json, os, sys
ctl = "$TC/ctl"
cmd, args = sys.argv[1], sys.argv[2:]
def flag(name):
    return args[args.index(name) + 1] if name in args else None
def on(name):
    return os.path.exists(os.path.join(ctl, name))
# The sandbox lets the stub write inside the root only: one log per run in
# the run's TMPDIR (source-check counts its calls there), and every call of
# every run in the root's stub-calls.log, which a case reads afterwards.
log = os.path.join(os.environ["TMPDIR"], "stub-run-calls.log")
with open(log, "a") as f:
    f.write(cmd + "\n")
with open("$TCR/stub-calls.log", "a") as f:
    f.write(" ".join([cmd] + args) + "\n")
db = flag("--db")
# A command that opens a library: with ctl/want_pass, only with the fixture's
# passphrase file (as the fixture command writes it).
if cmd in ("keys", "diff") and on("want_pass"):
    p = flag("--passphrase-file")
    if not p or open(p).read() != "stub-fixture-pass\n":
        print(json.dumps({"error": "wrong passphrase"}))
        sys.exit(2)
if cmd == "fixture":
    d = flag("--dir")
    shape = flag("--shape") or "empty"
    if os.listdir(d):
        print(json.dumps({"error": "not empty"}))
        sys.exit(2)
    with open(os.path.join(d, "master.db"), "w") as f:
        f.write("stub fixture library\n")
    os.makedirs(os.path.join(d, "share", "PIONEER", "USBANLZ"))
    with open(os.path.join(d, "fixture.passphrase"), "w") as f:
        f.write("stub-fixture-pass\n")
    tracks = 40 if shape == "default" else 0
    if on("fixture_wrong_shape"):
        shape = "other"
    with open(os.path.join(d, "fixture.json"), "w") as f:
        json.dump({"made_by": "stub", "passphrase": "stub-name", "passphrase_file": "fixture.passphrase",
                   "shape": {"name": shape}, "counts": {"tracks": tracks},
                   "track_ids": [str(10000 + i) for i in range(tracks)]}, f)
    if on("fixture_extra"):
        open(os.path.join(d, "master.db-wal"), "w").close()
    print(json.dumps({"ok": True}))
    sys.exit(0)
if cmd == "source-check":
    m, d = os.stat(db), os.stat(os.path.dirname(db))
    snap = lambda s: {"size": s.st_size, "mtime_ns": s.st_mtime_ns, "ctime_ns": s.st_ctime_ns,
                      "inode": s.st_ino, "device": s.st_dev, "links": s.st_nlink}
    n = len(open(log).read().split("source-check")) - 1
    bad = on("source_fail") or (n == 2 and on("source_fail_after"))
    print(json.dumps({"ok": not bad, "problems": [{"code": "stub", "message": "stub"}] if bad else [],
                      "notes": [], "file": snap(m), "folder": snap(d), "companions": {},
                      "sha256": hashlib.sha256(open(db, "rb").read()).hexdigest()}))
    sys.exit(1 if bad else 0)
if cmd == "quick-check":
    if on("unreadable_on_quick"):
        os.mkdir(os.path.join(os.path.dirname(db), "unreadable"), 0)
    if on("link_on_quick"):
        os.link(db, os.path.join(os.environ.get("TMPDIR", "/nonexistent"), "a-second-link"))
    record = os.path.join(os.path.dirname(db), "fixture.json")
    if os.path.exists(record):
        tracks = json.load(open(record))["counts"]["tracks"]
    else:
        tracks = 0 if os.path.exists(os.path.join(os.path.dirname(db), "fixture.passphrase")) else 3
    print(json.dumps({"ok": not on("quick_fail"), "quick_check": ["ok"], "tracks": tracks}))
    sys.exit(1 if on("quick_fail") else 0)
if cmd == "keys":
    keys = [{"pitch": p, "minor": m, "rows": 0, "classic": "Am", "camelot": "8A", "name": "Am",
             "holding": None, "analysed": None} for p in range(12) for m in (True, False)]
    rows = [{"id": "1", "name": "Am", "tracks": 1, "classic": "Am", "camelot": "8A"},
            {"id": "2", "name": "Cm", "tracks": 1, "classic": "Cm", "camelot": "5A"}] if on("key_rows") else []
    print(json.dumps({"notation": "classic", "rows": rows, "keys": keys}))
    sys.exit(0)
# usb.sh with ctl/usb_answers: a playlist change writes the library and
# names a new node.
if on("usb_answers") and cmd == "playlist" and "list" not in args:
    with open(db, "ab") as f:
        f.write(b"p")
    n = sum(1 for line in open(log) if line.strip() == "playlist")
    print(json.dumps({"outcome": {"status": "edited", "op": "stub", "changed": True, "rows": 1,
                                  "playlist": {"id": str(900000 + n), "kind": "playlist", "name": "stub",
                                               "path": ["stub"]}}}))
    sys.exit(0)
# The usb-* commands record their HOME and XDG_CONFIG_HOME (and whether the
# home folder is empty) in the root's stub-usb-env.log. usb-list lists;
# usb-export refuses, or with ctl/home_write writes into its home folder
# (with ctl/home_unreadable makes it unreadable),
# with ctl/export_changes_db changes master.db, with ctl/kill_on_usb_link
# stops the script when its folder is a link; with --abort-at it ends as
# the tool does. The reads answer nothing.
if cmd.startswith("usb-"):
    home = os.environ.get("HOME", "")
    empty = (not os.listdir(home)) if os.path.isdir(home) else "missing"
    with open("$TCR/stub-usb-env.log", "a") as f:
        f.write(f"{cmd} home={home} config={os.environ.get('XDG_CONFIG_HOME', '')} empty={empty}\n")
    folder = flag("--folder")
    if cmd == "usb-list":
        entries = []
        for top, dirs, files in os.walk(folder):
            for n in sorted(dirs + files):
                p = os.path.join(top, n)
                st = os.lstat(p)
                kind = "dir" if os.path.isdir(p) and not os.path.islink(p) else "file"
                entries.append({"path": os.path.relpath(p, folder), "type": kind, "size": st.st_size,
                                "mtime_ns": st.st_mtime_ns})
        print(json.dumps({"folder": folder, "entries": entries}))
        sys.exit(0)
    if cmd == "usb-export":
        if on("home_write"):
            open(os.path.join(home, "stub-settings"), "w").close()
        if on("home_unreadable"):
            os.chmod(home, 0o300)
        if on("export_changes_db"):
            with open(db, "ab") as f:
                f.write(b"e")
        if on("kill_on_usb_link") and os.path.islink(folder):
            import signal
            os.kill(os.getppid(), signal.SIGTERM)
        if "--abort-at" in args:
            print(json.dumps({"aborted_at": flag("--abort-at")}))
            sys.exit(2)
        print(json.dumps({"outcome": {"status": "refused", "reason": "stub", "message": "stub"}}))
        sys.exit(1)
    print(json.dumps({}))
    sys.exit(0)
# With ctl/edit_answers, diff says identical and readback finds every id,
# as edit.sh, playlist.sh and delete.sh read them.
if cmd == "diff" and on("edit_answers"):
    print(json.dumps({"identical": True, "tables": [], "analysis": [],
                      "tables_only_in_db": [], "tables_only_in_against": []}))
    sys.exit(0)
if cmd == "readback" and on("edit_answers"):
    # Every id is a track, but the ones edit.sh takes as unknown (9...).
    ids = args[args.index("--") + 1:]
    print(json.dumps({"tracks": [{"id": i, "details": {"title": "stub"}, "row": {}, "cues": []}
                                 if not i.startswith("99999")
                                 else {"id": i, "error": "no such track"} for i in ids]}))
    sys.exit(0)
# The cue reads: no cue on any track, and an id no cue row has.
if cmd == "cues":
    print(json.dumps({"db": db, "track": flag("--id"), "cues": []}))
    sys.exit(0)
if cmd == "cue-survey":
    print(json.dumps({"db": db, "tracks_with_cues": 0, "cues_read": 0, "hot": 0, "memory": 0, "loops": 0,
                      "differences": [], "unread": [], "tracks_with_shared_pads": 0, "shared_pads": [],
                      "unknown_cue_id": "4294967295",
                      "hot_cue_colors": [{"color": c, "color_name": f"Color {n}", "color_rgb": "#000000"}
                                         for n, c in enumerate([49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30,
                                                                32, 38, 41, 46], 1)]}))
    sys.exit(0)
# The reads of my-tags and playlist: the catalog (empty, or with
# ctl/my_tag_catalog one category of two tags) and an empty tree.
if cmd == "my-tags" and "--list" in args:
    tags = [{"id": "700002", "name": "Peak"}, {"id": "700003", "name": "Warm-up"}]
    cats = [{"schema_version": 1, "id": "700001", "name": "Situation", "tags": tags}] if on("my_tag_catalog") else []
    print(json.dumps({"categories": cats}))
    sys.exit(0)
if cmd == "playlist" and "list" in args:
    print(json.dumps({"playlists": []}))
    sys.exit(0)
# The artwork reads: every image refused (the stub reads none), and a share
# an artwork set may write into, unless ctl/share_unsafe.
if cmd == "artwork-check":
    print(json.dumps({"image": flag("--image"), "status": "refused", "reason": "stub", "message": "stub"}))
    sys.exit(1)
if cmd == "share-check":
    if on("share_unsafe"):
        print(json.dumps({"db": db, "ok": False, "reason": "target_unsafe", "message": "stub"}))
        sys.exit(1)
    print(json.dumps({"db": db, "ok": True, "share": os.path.join(os.path.dirname(db), "share")}))
    sys.exit(0)
# edit, delete, my-tags and playlist: with ctl/write_mode ignore_journal, a
# library in use is not refused; refuse_and_change refuses and still
# changes master.db. Otherwise a -journal beside the copy is refused
# (not_at_rest), and anything else is answered without a write: edited
# unchanged, or every id not found.
if cmd in ("edit", "delete", "my-tags", "playlist", "reload-tags", "cue"):
    mode = open(os.path.join(ctl, "write_mode")).read().strip() if on("write_mode") else "honest"
    in_use = os.path.exists(db + "-journal") and mode != "ignore_journal"
    if os.path.exists(db + "-journal") and on("kill_in_use"):
        # The script is stopped while its in-use file is there.
        import signal
        os.kill(os.getppid(), signal.SIGTERM)
    art = os.path.join(os.path.dirname(db), "share", "PIONEER", "Artwork")
    if on("kill_on_link") and os.path.isdir(art) and any(os.path.islink(os.path.join(art, n)) for n in os.listdir(art)):
        # The script is stopped while its link in the share is there.
        import signal
        os.kill(os.getppid(), signal.SIGTERM)
    if mode == "refuse_and_change":
        with open(db, "ab") as f:
            f.write(b"x")
    ids = [a for a in args[args.index("--") + 1:]] if "--" in args else []
    refused = {"status": "refused", "reason": "not_at_rest", "message": "stub"}
    if cmd == "reload-tags":
        # A reload the stub cannot make: every track's file is out of reach.
        if in_use or mode == "refuse_and_change":
            print(json.dumps({"outcome": dict(refused, id=flag("--id"))}))
            sys.exit(1)
        print(json.dumps({"outcome": {"status": "refused", "id": flag("--id"), "reason": "file_unreachable",
                                      "message": "stub: /nowhere is not a file here", "file": "/nowhere"}}))
        sys.exit(1)
    if cmd == "my-tags":
        asked = {"id": flag("--id"), "field": "my_tags", "op": flag("--op"), "tags": ids}
        if in_use or mode == "refuse_and_change":
            print(json.dumps({"outcome": dict(asked, **refused)}))
            sys.exit(1)
        print(json.dumps({"outcome": dict(asked, status="edited", changed=False, before=[], after=[], rows=0)}))
        sys.exit(0)
    if cmd == "cue":
        if in_use or mode == "refuse_and_change":
            print(json.dumps({"outcome": dict(refused, op="stub")}))
            sys.exit(1)
        # Every change made with no row written, on one stub cue.
        print(json.dumps({"outcome": {"status": "edited", "op": "stub", "cue": "900101", "changed": False,
                                      "rows": 0, "before": None, "after": None}}))
        sys.exit(0)
    if cmd == "playlist":
        if in_use or mode == "refuse_and_change":
            print(json.dumps({"outcome": dict(refused, op="stub")}))
            sys.exit(1)
        # Every change made with no row written, on one stub node.
        node = {"id": "900001", "name": "stub", "kind": "folder", "path": ["stub"]}
        print(json.dumps({"outcome": {"status": "edited", "op": "stub", "playlist": node, "changed": False, "rows": 0}}))
        sys.exit(0)
    if cmd == "edit":
        sets = [args[i + 1] for i, a in enumerate(args) if a == "--set"]
        if in_use or mode == "refuse_and_change":
            out = [{"status": "refused", "id": flag("--id"), "field": s.split("=")[0], "value": s.split("=", 1)[1],
                    "reason": "not_at_rest", "message": "stub"} for s in sets[:1]]
            print(json.dumps({"outcomes": out}))
            sys.exit(1)
        # With ctl/key_local_path, a key edit changed the track, whose file
        # is the path that file holds.
        key_path = open(os.path.join(ctl, "key_local_path")).read().strip() if on("key_local_path") else None
        out = [{"status": "edited", "id": flag("--id"), "field": s.split("=")[0], "value": s.split("=", 1)[1],
                "changed": bool(key_path) and s.startswith("key="), "local_path": key_path or "/nowhere"}
               for s in sets]
        print(json.dumps({"outcomes": out}))
        sys.exit(0)
    if in_use or mode == "refuse_and_change":
        print(json.dumps({"outcome": {"status": "refused", "ids": ids, "reason": "not_at_rest", "message": "stub"}}))
        sys.exit(1)
    print(json.dumps({"outcome": {"status": "deleted", "tracks": [], "not_found": ids, "rows": 0}}))
    sys.exit(1)
if cmd == "add":
    mode = open(os.path.join(ctl, "add_mode")).read().strip() if on("add_mode") else "refuse"
    local = args[-1]
    if mode == "fail":
        print(json.dumps({"outcomes": [{"status": "failed", "local_path": local,
                          "error": {"message": "stub failure"}, "library_changed": True}]}))
        sys.exit(2)
    if mode == "refuse_and_change":
        with open(db, "ab") as f:
            f.write(b"x")
    if mode == "add":
        # Added with no path map: stored as its local path.
        with open(db, "ab") as f:
            f.write(b"a")
        n = sum(1 for line in open(log) if line.strip() == "add")
        print(json.dumps({"outcomes": [{"status": "added", "id": str(800000 + n), "local_path": local,
                                        "stored_path": local}]}))
        sys.exit(0)
    print(json.dumps({"outcomes": [{"status": "refused", "local_path": local,
                      "reason": "unreadable", "message": "stub", "ids": []}]}))
    sys.exit(1)
print(json.dumps({"tracks": []}))
EOF
  chmod +x "$TC/tool"
}

# tcrun <script> <args...>: OUT (stdout and stderr) and RC. The environment is
# the operator's: the root, the protected list, the partial suffixes.
tcrun() {
  local s=$1
  shift
  OUT=$(env -u RBX_TESTCOPY_SANDBOXED RBX_TESTCOPY_DIR="$TCR" \
    RBX_TESTCOPY_PROTECTED="$TC/live:$TC/live/share:$TC/music" \
    RBX_TESTCOPY_PARTIAL_SUFFIXES=none "${TC_ENV[@]}" bash "$TCS/$s" "$@" 2>&1)
  RC=$?
}
TC_ENV=()

# tc_base <name>: a base taken with the stub tool.
tc_base() {
  tcrun take-base.sh --db "$TC/frozen/master.db" --name "$1" --tool "$TC/tool" --settle-secs 0
  eq "$RC" 0 "take-base $1 ($OUT)"
}

# tc_work: a working copy of base b1; sets W.
tc_work() {
  tc_base b1
  tcrun new-work.sh --base b1 --label t
  eq "$RC" 0 "new-work ($OUT)"
  W=$(tail -n1 <<<"$OUT")
}

marker() { sed -n "s/^$1=//p" "$W/.rbx-work"; }

case_tc_no_setpriv() {
  tc_world
  # A PATH without setpriv: every other command of /usr/bin and /bin.
  local f
  for f in /usr/bin/* /bin/*; do
    [ "$(basename "$f")" != setpriv ] || continue
    [ -e "$TC/nosetpriv/$(basename "$f")" ] || ln -s "$f" "$TC/nosetpriv/$(basename "$f")"
  done
  TC_ENV=(PATH="$TC/nosetpriv")
  tcrun new-work.sh --base b1
  TC_ENV=()
  eq "$RC" 30 "no setpriv: exit 30"
  has "$OUT" "setpriv is not installed" "it says why"
}

case_tc_setpriv_without_landlock() {
  tc_world
  printf '#!/bin/sh\necho "Usage: setpriv [options] <program>"\n' >"$TC/fakebin/setpriv"
  chmod +x "$TC/fakebin/setpriv"
  TC_ENV=(PATH="$TC/fakebin:$PATH")
  tcrun new-work.sh --base b1
  TC_ENV=()
  eq "$RC" 30 "a setpriv without Landlock: exit 30"
  has "$OUT" "no --landlock-access" "it says why"
}

case_tc_landlock_unavailable() {
  tc_world
  # shellcheck disable=SC2016 # the stub's own $1
  printf '#!/bin/sh\nif [ "$1" = --help ]; then echo " --landlock-access <access>"; exit 0; fi\necho "setpriv: landlock_create_ruleset failed" >&2\nexit 1\n' >"$TC/fakebin/setpriv"
  chmod +x "$TC/fakebin/setpriv"
  TC_ENV=(PATH="$TC/fakebin:$PATH")
  tcrun new-work.sh --base b1
  TC_ENV=()
  eq "$RC" 30 "Landlock unavailable: exit 30"
  has "$OUT" "Landlock is not available" "it says why"
}

case_tc_self_test_catches_a_setpriv_that_ignores_landlock() {
  tc_world
  # Claims Landlock, then runs the command with no_new_privs but no Landlock.
  local real
  real=$(command -v setpriv)
  cat >"$TC/fakebin/setpriv" <<EOF
#!/bin/bash
if [ "\$1" = --help ]; then echo " --landlock-access <access>"; exit 0; fi
while [ "\$1" != -- ]; do shift; done
shift
exec $real --no-new-privs -- "\$@"
EOF
  chmod +x "$TC/fakebin/setpriv"
  TC_ENV=(PATH="$TC/fakebin:$PATH")
  tcrun new-work.sh --base b1
  TC_ENV=()
  eq "$RC" 30 "no Landlock in force: exit 30"
  has "$OUT" "was allowed; Landlock is not in force" "the self-test says why"
  eq "$(find "$TC/state" -maxdepth 1 -name '.rbx-testcopy-probe*' | wc -l)" 0 "the probe is removed"
}

# tc_by_hand <setpriv prefix...> -- <env assignments...>: new-work.sh with the
# sandbox flag set by hand, as if inside; OUT and RC.
tc_by_hand() {
  local -a pre=()
  while [ "$1" != -- ]; do pre+=("$1"); shift; done
  shift
  mkdir -p "$TCR/tmp/run.hand/tmp"
  OUT=$(env -i PATH="$PATH" RBX_TESTCOPY_SANDBOXED=1 RBX_TESTCOPY_DIR="$TCR" \
    RBX_TESTCOPY_PROTECTED="$TC/live" TMPDIR="$TCR/tmp/run.hand/tmp" "$@" \
    "${pre[@]}" bash "$TCS/new-work.sh" --base b1 2>&1)
  RC=$?
}

case_tc_self_test_catches_the_flag_set_by_hand() {
  tc_world
  local -a nnp=(setpriv --no-new-privs)
  # The flag alone: no no_new_privs.
  tc_by_hand --
  eq "$RC" 30 "the sandbox flag without the sandbox: exit 30"
  has "$OUT" "no_new_privs is not set" "it says why"
  # With no_new_privs but no Landlock: the self-test.
  tc_by_hand "${nnp[@]}" --
  eq "$RC" 30 "no_new_privs without Landlock: exit 30"
  has "$OUT" "was allowed; Landlock is not in force" "the self-test says why"
  eq "$(find "$TC/state" -maxdepth 1 -name '.rbx-testcopy-probe*' | wc -l)" 0 "the probe is removed"
  # The fail-open a review found: a parent this user cannot write.
  chmod a-w "$TC/state"
  tc_by_hand "${nnp[@]}" --
  chmod u+w "$TC/state"
  eq "$RC" 30 "the flag by hand with a parent that is not writable: exit 30"
  has "$OUT" "is not writable by this user" "it says why"
  # A TMPDIR that is not the run's own.
  tc_by_hand "${nnp[@]}" -- TMPDIR="$TCR"
  eq "$RC" 30 "another TMPDIR: exit 30"; has "$OUT" "TMPDIR is not this run's temp folder" "named"
  # A protected list that is not canonical, or holds a newline.
  tc_by_hand "${nnp[@]}" -- RBX_TESTCOPY_PROTECTED="$TC/live/../live"
  eq "$RC" 30 "a protected entry that is not canonical: exit 30"; has "$OUT" "not canonical" "named"
  tc_by_hand "${nnp[@]}" -- RBX_TESTCOPY_PROTECTED="$TC/live"$'\n'"$TC/music"
  eq "$RC" 30 "a newline in the protected list inside: exit 30"; has "$OUT" "holds a newline" "named"
  # A root of /.
  tc_by_hand "${nnp[@]}" -- RBX_TESTCOPY_DIR=/
  eq "$RC" 30 "a root of / inside: exit 30"; has "$OUT" "cannot be /" "named"
}

case_tc_parent_and_root_outside() {
  tc_world
  chmod a-w "$TC/state"
  tcrun new-work.sh --base b1
  chmod u+w "$TC/state"
  eq "$RC" 30 "a parent that is not writable: exit 30"
  has "$OUT" "is not writable by this user" "it says why"
  OUT=$(env RBX_TESTCOPY_DIR=/ RBX_TESTCOPY_PROTECTED="$TC/live" bash "$TCS/new-work.sh" --base b1 2>&1)
  RC=$?
  eq "$RC" 30 "a root of /: exit 30"; has "$OUT" "cannot be /" "named"
  OUT=$(env RBX_TESTCOPY_DIR="$TCR" RBX_TESTCOPY_PROTECTED="$TC/live"$'\n'"$TC/music" bash "$TCS/new-work.sh" --base b1 2>&1)
  RC=$?
  eq "$RC" 30 "a newline in the protected list: exit 30"; has "$OUT" "holds a newline" "named"
  eq "$(ls -A "$TCR")" "" "nothing made"
}

case_tc_self_test_denies_a_write_outside_the_root() {
  tc_world
  tcrun new-work.sh --base none-yet
  eq "$RC" 1 "no such base: exit 1, after the self-test"
  has "$OUT" "a write to $TC/state was denied (self-test passed)" "the self-test ran and passed"
  eq "$(find "$TC/state" -maxdepth 1 -name '.rbx-testcopy-probe*' | wc -l)" 0 "nothing written beside the root"
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
}

case_tc_root_and_protected_list() {
  tc_world
  local saved_root=$TCR
  TCR="$TC/missing"
  tcrun new-work.sh --base b1
  eq "$RC" 30 "a missing root: 30"; has "$OUT" "does not exist" "missing root named"
  TCR=$saved_root
  local p
  for p in "" "relative/x" "$TC/live::$TC/music" "$TC/nope" "$TC/live:" "$TC/state" "$TCR/inside"; do
    mkdir -p "$TCR/inside"
    OUT=$(env RBX_TESTCOPY_DIR="$TCR" RBX_TESTCOPY_PROTECTED="$p" bash "$TCS/new-work.sh" --base b1 2>&1)
    RC=$?
    eq "$RC" 30 "protected '$p': 30 ($OUT)"
  done
  OUT=$(env -u RBX_TESTCOPY_PROTECTED RBX_TESTCOPY_DIR="$TCR" bash "$TCS/new-work.sh" --base b1 2>&1)
  RC=$?
  eq "$RC" 30 "protected unset: 30"; has "$OUT" "RBX_TESTCOPY_PROTECTED is not set" "named"
  # The default root, under the state folder.
  OUT=$(env -u RBX_TESTCOPY_DIR RBX_STATE_DIR="$TC/st" RBX_TESTCOPY_PROTECTED="$TC/live" bash "$TCS/new-work.sh" --base b1 2>&1)
  RC=$?
  eq "$RC" 30 "the default root must exist"; has "$OUT" "$TC/st/testcopy does not exist" "the default is RBX_STATE_DIR/testcopy"
}

case_tc_bad_names() {
  tc_world
  local n
  for n in "a/b" ".." "." "a b" "x;y"; do
    tcrun take-base.sh --db "$TC/frozen/master.db" --name "$n" --tool "$TC/tool"
    eq "$RC" 2 "base name '$n' refused"
    tcrun new-work.sh --base b1 --label "$n"
    eq "$RC" 2 "label '$n' refused"
  done
  eq "$(ls -A "$TCR")" "" "nothing made"
}

case_tc_take_base() {
  tc_world
  tc_base b1
  local base=$TCR/bases/b1
  eq "$(tail -n1 <<<"$OUT")" "$base" "prints the base's path"
  eq "$(find "$base" -perm /222 | wc -l)" 0 "the base is read-only"
  if (cd "$base" && sha256sum --quiet -c SHA256SUMS); then pass; else fail "SHA256SUMS matches"; fi
  has "$(cat "$base/base.json")" '"tracks": 3' "base.json has the track count"
  if cmp -s "$base/master.db" "$TC/frozen/master.db"; then pass; else fail "the copy is the source"; fi
  tcrun take-base.sh --db "$TC/frozen/master.db" --name b1 --tool "$TC/tool" --settle-secs 0
  eq "$RC" 1 "a base is never taken twice"
  # The partial suffixes are required.
  OUT=$(env -u RBX_TESTCOPY_PARTIAL_SUFFIXES RBX_TESTCOPY_DIR="$TCR" RBX_TESTCOPY_PROTECTED="$TC/live" \
    bash "$TCS/take-base.sh" --db "$TC/frozen/master.db" --name b2 --tool "$TC/tool" 2>&1)
  RC=$?
  eq "$RC" 30 "RBX_TESTCOPY_PARTIAL_SUFFIXES unset: 30"
  # A source in a protected folder, or the stub's source-check saying no.
  cp "$TC/frozen/master.db" "$TC/live/master.db"
  tcrun take-base.sh --db "$TC/live/master.db" --name b3 --tool "$TC/tool" --settle-secs 0
  eq "$RC" 1 "a protected source is refused"; has "$OUT" "is inside the protected" "named"
  : >"$TC/ctl/source_fail"
  tcrun take-base.sh --db "$TC/frozen/master.db" --name b4 --tool "$TC/tool" --settle-secs 0
  rm "$TC/ctl/source_fail"
  eq "$RC" 1 "a source that is not at rest is refused"
  if [ ! -e "$TCR/bases/b3" ] && [ ! -e "$TCR/bases/b4" ]; then pass; else fail "refused bases are not made"; fi
}

case_tc_make_fixture_base() {
  tc_world
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 0 "a fixture base is made ($OUT)"
  local base=$TCR/bases/fx
  eq "$(tail -n1 <<<"$OUT")" "$base" "prints the base's path"
  has "$OUT" "was denied (self-test passed)" "in the sandbox"
  eq "$(cd "$base" && find . -mindepth 1 -printf '%P\n' | LC_ALL=C sort | tr '\n' ' ')" \
    "SHA256SUMS base.json fixture.json fixture.passphrase master.db share share/PIONEER share/PIONEER/USBANLZ " \
    "the base holds the tool's files, base.json and SHA256SUMS"
  eq "$(find "$base" -perm /222 | wc -l)" 0 "the base is read-only"
  eq "$(find "$base" -type f -links +1 | wc -l)" 0 "one link per file"
  if (cd "$base" && sha256sum --quiet -c SHA256SUMS); then pass; else fail "SHA256SUMS matches"; fi
  eq "$(cut -c67- "$base/SHA256SUMS" | tr '\n' ' ')" "master.db base.json fixture.json fixture.passphrase " \
    "SHA256SUMS covers every file"
  local bj
  bj=$(cat "$base/base.json")
  has "$bj" '"fixture": true' "base.json marks a fixture"
  has "$bj" '"tracks": 0' "and has its track count"
  has "$bj" '"passphrase_file": "fixture.passphrase"' "and names its passphrase file"
  has "$bj" '"made_by": {' "and the tool's record"
  eq "$(ls -A "$TCR/tmp")" "" "the staging folder went with the run"
  # A name that exists: refused, the base untouched.
  local sums
  sums=$(cat "$base/SHA256SUMS")
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 1 "an existing name is refused"
  has "$OUT" "bases are never written again" "it says why"
  eq "$(cat "$base/SHA256SUMS")" "$sums" "the base is unchanged"
  if (cd "$base" && sha256sum --quiet -c SHA256SUMS); then pass; else fail "the base still matches"; fi
  tc_base b1
  tcrun make-fixture-base.sh --name b1 --tool "$TC/tool"
  eq "$RC" 1 "a taken base's name is refused too"
  # A fixture folder with anything else in it: refused, nothing kept.
  : >"$TC/ctl/fixture_extra"
  tcrun make-fixture-base.sh --name fx2 --tool "$TC/tool"
  rm "$TC/ctl/fixture_extra"
  eq "$RC" 1 "a fixture folder with a -wal is refused"
  has "$OUT" "does not hold exactly the tool's files" "it says why"
  if [ ! -e "$TCR/bases/fx2" ]; then pass; else fail "no base is made"; fi
  for n in "a/b" ".."; do
    tcrun make-fixture-base.sh --name "$n" --tool "$TC/tool"
    eq "$RC" 2 "base name '$n' refused"
  done
}

case_tc_fixture_base_passphrase_goes_with_the_working_copy() {
  tc_world
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 0 "a fixture base ($OUT)"
  tcrun new-work.sh --base fx --label f
  eq "$RC" 0 "new-work from a fixture base ($OUT)"
  W=$(tail -n1 <<<"$OUT")
  eq "$(marker fixture)" 1 "the marker says fixture=1"
  if cmp -s "$W/fixture.passphrase" "$TCR/bases/fx/fixture.passphrase"; then pass; else fail "the passphrase file is copied"; fi
  # add.sh and compare-returned.sh use it with no --passphrase-file: the stub
  # refuses keys and diff without it.
  : >"$TC/ctl/want_pass"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  hasnt "$OUT" "keys failed" "add.sh passes the working copy's passphrase file"
  has "$OUT" "generating the audio" "and goes on"
  cp "$W/library/master.db" "$W/returned/master.db"
  mkdir -p "$W/returned/share"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool"
  hasnt "$OUT" "the diff failed" "compare-returned passes it too"
  has "$OUT" "the report could not be written" "and gets past the diff (the stub's has no tables)"
  # A copy base's working copy gets none: the stub's keys refuses.
  tc_base b1
  tcrun new-work.sh --base b1 --label c
  W=$(tail -n1 <<<"$OUT")
  eq "$(marker fixture)" 0 "a copy base's marker says fixture=0"
  if [ ! -e "$W/fixture.passphrase" ]; then pass; else fail "no passphrase file"; fi
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  has "$OUT" "keys failed" "no passphrase file is made up for a copy base"
  rm "$TC/ctl/want_pass"
  # A fixture base whose SHA256SUMS lacks the passphrase file is refused.
  chmod -R u+w "$TCR/bases/fx"
  sed -i '/fixture.passphrase$/d' "$TCR/bases/fx/SHA256SUMS"
  chmod -R a-w "$TCR/bases/fx"
  tcrun new-work.sh --base fx --label g
  eq "$RC" 1 "a fixture base without its passphrase in SHA256SUMS is refused"
  has "$OUT" "no fixture.passphrase in its SHA256SUMS" "it says why"
}

case_tc_pack_refuses_a_fixture_base_s_working_copy() {
  tc_world
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 0 "a fixture base ($OUT)"
  tcrun new-work.sh --base fx --label p
  eq "$RC" 0 "new-work from it ($OUT)"
  W=$(tail -n1 <<<"$OUT")
  # Accepted as far as pack.sh reads it: only the fixture marks stop it.
  echo '{"ok": true, "tracks": []}' >"$W/reports/accept-report.json"
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "pack.sh refuses a fixture base's working copy: exit 1"
  has "$OUT" "its .rbx-work says fixture=1" "by the marker"
  has "$OUT" "rekordbox cannot open a fixture library" "it says why"
  has "$OUT" "needs a base taken from a rekordbox library with take-base.sh" "and what the check needs"
  if [ ! -e "$W/outbox" ]; then pass; else fail "no outbox is made"; fi
  # Without the marker line: the base's base.json still says fixture.
  sed -i '/^fixture=/d' "$W/.rbx-work"
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "refused by base.json alone"
  has "$OUT" "its base's base.json says fixture" "named"
  if [ ! -e "$W/outbox" ]; then pass; else fail "still no outbox"; fi
  # A copy base's working copy gets past the marks.
  tc_base b1
  tcrun new-work.sh --base b1 --label c
  W=$(tail -n1 <<<"$OUT")
  echo '{"ok": true, "tracks": []}' >"$W/reports/accept-report.json"
  tcrun pack.sh --work "$W"
  hasnt "$OUT" "fixture library" "a copy base's working copy is not refused as a fixture"
  # Unless it holds a fixture.passphrase.
  chmod -R u+w "$W/outbox" 2>/dev/null
  rm -rf "$W/outbox"
  printf 'x\n' >"$W/fixture.passphrase"
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "refused by a fixture.passphrase in the working copy"
  has "$OUT" "it holds fixture.passphrase" "named"
  if [ ! -e "$W/outbox" ]; then pass; else fail "no outbox"; fi
}

case_tc_make_fixture_base_removes_what_it_made_on_failure() {
  tc_world
  # quick-check of the copy fails: the base folder, its files and share/
  # are already made by then.
  : >"$TC/ctl/quick_fail"
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  rm "$TC/ctl/quick_fail"
  eq "$RC" 1 "a quick-check that fails stops the run"
  has "$OUT" "fails quick_check alone" "it says why"
  if [ ! -e "$TCR/bases/fx" ]; then pass; else fail "no bases/fx is left"; fi
  eq "$(ls -A "$TCR/tmp")" "" "the staging folder went with the run"
  # The name is free again.
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 0 "the base can be made afterwards ($OUT)"
}

case_tc_fixture_passphrase_missing_or_overridden() {
  tc_world
  tcrun make-fixture-base.sh --name fx --tool "$TC/tool"
  eq "$RC" 0 "a fixture base ($OUT)"
  tcrun new-work.sh --base fx --label o
  W=$(tail -n1 <<<"$OUT")
  : >"$TC/ctl/want_pass"
  printf 'stub-fixture-pass\n' >"$TC/right-pass"
  printf 'wrong\n' >"$TC/wrong-pass"
  # An explicit --passphrase-file wins over the working copy's own.
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T --passphrase-file "$TC/wrong-pass"
  eq "$RC" 1 "the explicit file is used"
  has "$OUT" "keys failed" "so the stub's keys refuses the wrong one"
  eq "$(ls -A "$W/audio")" "" "nothing generated"
  # fixture=1 with fixture.passphrase missing: refused, before anything.
  rm "$W/fixture.passphrase"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a fixture working copy without its passphrase file is refused"
  has "$OUT" "holds no fixture.passphrase" "it says why"
  hasnt "$OUT" "the library's keys" "the tool is not called"
  eq "$(ls -A "$W/audio")" "" "nothing generated"
  # With an explicit file, the missing one is not needed.
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T --passphrase-file "$TC/right-pass"
  hasnt "$OUT" "keys failed" "the explicit file opens it"
  has "$OUT" "generating the audio" "and the run goes on"
  # compare-returned refuses the same way without the file or a flag.
  cp "$W/library/master.db" "$W/returned/master.db"
  mkdir -p "$W/returned/share"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "compare-returned refuses it too"
  has "$OUT" "holds no fixture.passphrase" "it says why"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool" --passphrase-file "$TC/right-pass"
  hasnt "$OUT" "the diff failed" "an explicit file is enough"
  rm "$TC/ctl/want_pass"
}

case_tc_take_base_removes_only_what_it_made() {
  tc_world
  tc_base b1
  : >"$TC/ctl/source_fail_after"
  tcrun take-base.sh --db "$TC/frozen/master.db" --name b2 --tool "$TC/tool" --settle-secs 0
  eq "$RC" 1 "a source-check that fails after the copy stops the run"
  if [ ! -e "$TCR/bases/b2" ]; then pass; else fail "the new base is removed"; fi
  if [ -f "$TCR/bases/b1/master.db" ]; then pass; else fail "the other base stays"; fi
  rm "$TC/ctl/source_fail_after"
}

case_tc_take_base_refuses_a_hard_link_before_chmod() {
  tc_world
  : >"$TC/ctl/link_on_quick"
  tcrun take-base.sh --db "$TC/frozen/master.db" --name b1 --tool "$TC/tool" --settle-secs 0
  eq "$RC" 1 "a second hard link stops the run"
  has "$OUT" "hard links" "it says why"
  if [ ! -e "$TCR/bases/b1" ]; then pass; else fail "the base is removed"; fi
}

case_tc_take_base_stops_when_it_cannot_list_the_base() {
  tc_world
  : >"$TC/ctl/unreadable_on_quick"
  tcrun take-base.sh --db "$TC/frozen/master.db" --name b1 --tool "$TC/tool" --settle-secs 0
  eq "$RC" 1 "a find that fails stops the run"
  has "$OUT" "cannot list every file of" "it says why"
  if [ ! -e "$TCR/bases/b1/base.json" ]; then pass; else fail "no base.json is written"; fi
}

case_tc_compare_returned_keeps_the_diff_when_the_report_fails() {
  tc_world
  tc_work
  echo '{}' >"$W/reports/accept-report.json"
  cp "$W/library/master.db" "$W/returned/master.db"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a report that cannot be written fails the run"
  has "$OUT" "the diff is in" "it names the kept diff"
  eq "$(find "$W/reports" -name 'returned-*.json' | wc -l)" 1 "the raw diff JSON is kept"
}

case_tc_new_work_verifies_the_base() {
  tc_world
  tc_work
  eq "$(marker state)" ready "the marker says ready"
  eq "$(marker adds)" 0 "no adds yet"
  if [ -d "$W/library/share/PIONEER/USBANLZ" ]; then pass; else fail "the share folder is made"; fi
  chmod u+w "$TCR/bases/b1" "$TCR/bases/b1/master.db"
  printf 'changed' >>"$TCR/bases/b1/master.db"
  tcrun new-work.sh --base b1
  eq "$RC" 1 "a changed base is refused"; has "$OUT" "does not match its SHA256SUMS" "named"
}

case_tc_targets_outside_the_root() {
  tc_world
  tc_work
  mkdir -p "$TC/elsewhere"
  : >"$TC/elsewhere/.rbx-work"
  tcrun discard-work.sh --work "$TC/elsewhere"
  eq "$RC" 1 "a folder outside the root is refused"
  if [ -f "$TC/elsewhere/.rbx-work" ]; then pass; else fail "it stays"; fi
  ln -s "$TC/elsewhere" "$TCR/work/link"
  tcrun discard-work.sh --work "$TCR/work/link"
  eq "$RC" 1 "a symlink out of the root is refused"
  if [ -f "$TC/elsewhere/.rbx-work" ]; then pass; else fail "its target stays"; fi
  tcrun add.sh --work "$TCR/work/link" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "add through a symlink out of the root is refused"
  tcrun pack.sh --work "$TCR/bases/b1"
  eq "$RC" 1 "an outbox is never built from a base"
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "pack without an accepted add is refused"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix relative/x
  eq "$RC" 2 "a relative library prefix is refused"
  mkdir -p "$TC/a" "$TC/b"
  : >"$TC/a/x.wav"
  : >"$TC/b/x.wav"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T --audio "$TC/a/x.wav" --audio "$TC/b/x.wav"
  eq "$RC" 2 "two --audio files of one name are refused"
  eq "$(ls -A "$W/audio")" "" "nothing generated"
}

case_tc_targets_through_a_symlink() {
  tc_world
  tc_work
  echo '{}' >"$W/reports/accept-report.json"
  # returned/ as a link to a library elsewhere: outside the root.
  rmdir "$W/returned"
  ln -s "$TC/live" "$W/returned"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a returned/ that links outside the root is refused"
  has "$OUT" "is outside the test-copy root" "named"
  # returned/ as a link to another working copy's library, inside the root.
  rm "$W/returned"
  tcrun new-work.sh --base b1 --label other
  local other
  other=$(tail -n1 <<<"$OUT")
  ln -s "$other/library" "$W/returned"
  tcrun compare-returned.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a returned/ that links to another library is refused"
  has "$OUT" "is reached through a symlink" "named"
  # library/ or its share as a link: add and pack refuse.
  mv "$other/library" "$other/library.real"
  ln -s library.real "$other/library"
  tcrun add.sh --work "$other" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "add with library/ as a link is refused"
  has "$OUT" "is reached through a symlink" "named"
  tcrun pack.sh --work "$other"
  eq "$RC" 1 "pack with library/ as a link is refused"
  has "$OUT" "is reached through a symlink" "named"
  eq "$(ls -A "$other/audio")" "" "nothing generated"
}

case_tc_marker_states() {
  tc_world
  tc_work
  local before
  before=$(marker master_sha256)
  # Refusals that leave master.db unchanged: ready (the mismatches fail the run).
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "unexpected refusals fail the acceptance"
  eq "$(marker state)" ready "refusals leave the marker ready"
  eq "$(marker master_sha256)" "$before" "and the digest as it was"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a second run on the same working copy is refused"
  has "$OUT" "already ran the acceptance" "it says why"
  # A failure: the marker stays at adding, and the next run refuses.
  tcrun new-work.sh --base b1 --label f
  W=$(tail -n1 <<<"$OUT")
  echo fail >"$TC/ctl/add_mode"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a failed add stops the run"
  eq "$(marker state)" adding "a failure leaves adding"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a working copy marked adding is refused"
  has "$OUT" "marked 'adding'" "it says why"
  # A refusal that changed master.db: adding.
  tcrun new-work.sh --base b1 --label g
  W=$(tail -n1 <<<"$OUT")
  echo refuse_and_change >"$TC/ctl/add_mode"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a refusal that changed master.db stops the run"
  eq "$(marker state)" adding "and leaves adding"
  # master.db changed outside the scripts: refused.
  tcrun new-work.sh --base b1 --label h
  W=$(tail -n1 <<<"$OUT")
  printf 'x' >>"$W/library/master.db"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "a master.db changed outside the scripts is refused"
  has "$OUT" "changed outside these scripts" "it says why"
}

case_tc_discard_changes_no_file_mode_and_skips_mounts() {
  tc_world
  tc_work
  # A file outside the root, hard-linked into the working copy and read-only:
  # discarding must not make it writable.
  printf 'outside\n' >"$TC/outside.txt"
  chmod 0400 "$TC/outside.txt"
  ln "$TC/outside.txt" "$W/audio/linked.txt"
  mkdir "$W/audio/ro"
  : >"$W/audio/ro/f"
  chmod 0500 "$W/audio/ro"
  tcrun discard-work.sh --work "$W"
  eq "$RC" 0 "the working copy is discarded ($OUT)"
  if [ ! -e "$W" ]; then pass; else fail "it is gone"; fi
  eq "$(stat -c %a "$TC/outside.txt")" 400 "the outside file's mode is unchanged"
  # A mount point under a working copy: found in mountinfo, octal escapes
  # undone; a sibling with the same prefix is not under it.
  local info="$TC/mountinfo"
  printf '%s\n' \
    "22 1 8:1 / / rw - ext4 /dev/sda1 rw" \
    "40 22 0:50 / ${TCR// /\\040}/work/x-other rw - tmpfs tmpfs rw" \
    "41 22 0:51 / ${TCR// /\\040}/work/x/share\\040dir rw - tmpfs tmpfs rw" >"$info"
  local out
  # shellcheck source=/dev/null
  out=$( . "$TCS/lib/sandbox.sh"; tc_mounts_under "$TCR/work/x" "$info")
  eq "$?" 0 "a mount under the folder is found"
  eq "$out" "$TCR/work/x/share dir" "the mount point, unescaped; not the sibling"
  # shellcheck source=/dev/null
  out=$( . "$TCS/lib/sandbox.sh"; tc_mounts_under "$TCR/work/y" "$info")
  eq "$?" 1 "no mount under another folder"
}

case_tc_returned_report_says_kept_only_of_what_was_compared() {
  local d="$T/rr" out
  mkdir -p "$d"
  printf '%s' '{"tracks": [{"id": "1", "title": "one", "row_only": true}, {"id": "2", "title": "two", "row_only": true}]}' >"$d/report.json"
  # The returned library dropped the BPM column and track 2.
  printf '%s' '{"against": "w", "identical": false, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [],
    "tables": [{"name": "djmdContent", "columns_compared": ["ID", "KeyID", "Analysed"], "columns_added": [],
    "columns_removed": ["BPM"], "columns_reordered": false, "rows_added": [], "rows_changed": [],
    "rows_removed": [{"ID": "2", "KeyID": "1", "Analysed": "105"}]}]}' >"$d/diff.json"
  out=$(python3 -I -B "$TCS/lib/tc.py" returned-report "$d/diff.json" "$d/report.json" "$d/out.txt")
  eq "$?" 0 "the report is written"
  has "$out" "kept: KeyID, Analysed" "kept: only the compared columns"
  has "$out" "not compared (columns differ): BPM" "the dropped column is not compared"
  hasnt "$out" "kept: BPM" "BPM is never said to be kept"
  has "$(sed -n '/- two/,/^- /p' <<<"$out")" "missing from the returned library" "the dropped track is missing"
  # No djmdContent at all in the returned library.
  printf '%s' '{"against": "w", "identical": false, "tables_only_in_db": [], "tables_only_in_against": ["djmdContent", "djmdKey"],
    "analysis": [], "tables": []}' >"$d/diff2.json"
  out=$(python3 -I -B "$TCS/lib/tc.py" returned-report "$d/diff2.json" "$d/report.json" "$d/out2.txt")
  eq "$(grep -c 'missing from the returned library' <<<"$out")" 3 "both tracks and djmdKey are missing"
  hasnt "$out" "kept:" "nothing is said to be kept"
}

case_tc_discard_work() {
  tc_world
  tc_work
  local first=$W
  tcrun new-work.sh --base b1 --label second
  local second
  second=$(tail -n1 <<<"$OUT")
  tcrun discard-work.sh --work "$first"
  eq "$RC" 0 "a working copy is discarded"
  if [ ! -e "$first" ] && [ -d "$second" ]; then pass; else fail "only that one"; fi
  mkdir "$TCR/work/no-marker"
  tcrun discard-work.sh --work "$TCR/work/no-marker"
  eq "$RC" 1 "a folder without .rbx-work is refused"
  touch -d '3 days ago' "$second/.rbx-work"
  tcrun discard-work.sh --older-than 5
  if [ -d "$second" ]; then pass; else fail "a younger working copy stays"; fi
  tcrun discard-work.sh --older-than 2
  eq "$RC" 0 "--older-than runs"
  if [ ! -e "$second" ] && [ -d "$TCR/work/no-marker" ]; then pass; else fail "only the older working copy goes"; fi
  if [ -d "$TCR/bases/b1" ]; then pass; else fail "bases are never discarded"; fi
}

case_tc_make_fixture_base_shapes() {
  tc_world
  tcrun make-fixture-base.sh --name pop --tool "$TC/tool" --shape default
  eq "$RC" 0 "a fixture base of the default shape ($OUT)"
  has "$OUT" "shape default, 40 tracks" "it names its shape and track count"
  has "$(cat "$TCR/bases/pop/base.json")" '"shape": "default"' "base.json names the shape"
  has "$(cat "$TCR/bases/pop/base.json")" '"tracks": 40' "and the track count"
  tcrun make-fixture-base.sh --name e --tool "$TC/tool"
  eq "$RC" 0 "no --shape is the empty shape"
  has "$(cat "$TCR/bases/e/base.json")" '"shape": "empty"' "named empty"
  tcrun make-fixture-base.sh --name x --tool "$TC/tool" --shape big
  eq "$RC" 2 "an unknown shape is a usage error"
  : >"$TC/ctl/fixture_wrong_shape"
  tcrun make-fixture-base.sh --name w --tool "$TC/tool" --shape default
  rm "$TC/ctl/fixture_wrong_shape"
  eq "$RC" 1 "a record of another shape is refused"
  has "$OUT" "not 'default'" "it says why"
  if [ ! -e "$TCR/bases/w" ]; then pass; else fail "no base is made"; fi
}

# tc_accepted: a working copy of base b1 (W) with a passing add report.
tc_accepted() {
  tc_work
  tc_report
}

# tc_report: a passing add report in W, as edit.sh reads it, and key rows in
# the stub's library.
tc_report() {
  cat >"$W/reports/accept-report.json" <<JSON
{"ok": true, "library_prefix": "/Volumes/T", "tracks": [
 {"label": "clicks/a.wav", "id": "101", "stored_path": "/Volumes/T/clicks/a.wav", "local_path": "$W/audio/clicks/a.wav", "row_only": false, "key": "Am"},
 {"label": "keys/k.aiff", "id": "102", "stored_path": "/Volumes/T/keys/k.aiff", "local_path": "$W/audio/keys/k.aiff", "row_only": false, "key": "Cm"},
 {"label": "control/c.wav", "id": "103", "stored_path": "/Volumes/T/control/c.wav", "local_path": "$W/audio/control/c.wav", "row_only": true, "key": null}]}
JSON
  : >"$TC/ctl/key_rows"
  : >"$TC/ctl/edit_answers"
}

case_tc_new_work_counts_edits_and_deletes() {
  tc_world
  tc_work
  eq "$(marker edits)" 0 "no edits yet"
  eq "$(marker deletes)" 0 "no deletes yet"
  eq "$(marker playlists)" 0 "no playlist changes yet"
  eq "$(marker cues)" 0 "no cue edits yet"
  eq "$(marker usb_exports)" 0 "no exports yet"
  if [ -d "$W/usb" ] && [ -z "$(ls -A "$W/usb")" ]; then pass; else fail "an empty usb/ is made"; fi
  eq "$(stat -c %a "$W/usb")" 700 "usb/ is 0700"
}

case_tc_edit_runs_its_steps_with_snapshots_and_marks() {
  tc_world
  tc_work
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "edit.sh needs add.sh's report"; has "$OUT" "run add.sh first" "it says why"
  echo '{"ok": false}' >"$W/reports/accept-report.json"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "and a passing one"; has "$OUT" "did not pass" "it says why"
  tc_report
  local before
  before=$(marker master_sha256)
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  # The stub edits nothing and diffs nothing: every step after the in-use
  # case is a mismatch, and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "in-use (1 of 1): ok" "the in-use case is refused and checked first"
  has "$OUT" "key-tag-wav" "every step runs"
  has "$OUT" "lock-refusals" "the lock steps run"
  has "$OUT" "my-tags-unknown-tag" "and, with no tag in the catalog, the My Tag refusal only"
  hasnt "$OUT" "my-tags-add" "no My Tag edit without two tags"
  has "$(cat "$TCR/stub-calls.log")" "^my-tags --db .* --list" "the catalog is read"
  has "$(cat "$TCR/stub-calls.log")" "^edit .*--set analysis_lock=1 " "the lock is an edit"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker master_sha256)" "$before" "the digest as it was"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'edit-*' | wc -l)" 14 "one snapshot per step (no base track in a copy base)"
  eq "$(stat -c %a "$W/snapshots" "$W/snapshots/edit-00-in-use")" $'700\n700' "snapshot folders are 0700"
  eq "$(stat -c %a "$W/snapshots/edit-00-in-use/master.db")" 600 "and their files 0600"
  if cmp -s "$W/snapshots/edit-00-in-use/master.db" "$W/library/master.db"; then pass; else fail "the snapshot is the library"; fi
  if [ -f "$W/reports/edit-report.json" ] && [ -f "$W/reports/edit-report.txt" ]; then pass; else fail "the report is written"; fi
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the edit acceptance" "it says why"
}

case_tc_edit_in_use_not_refused_or_a_refusal_that_writes() {
  tc_world
  tc_accepted
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" editing "the working copy stays marked editing"
  rm "$TC/ctl/write_mode"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a working copy marked editing is refused"; has "$OUT" "marked 'editing'" "it says why"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  tc_report
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "a refused edit changed library/master.db" "it says why"
  eq "$(marker state)" editing "and leaves editing"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  # A journal already beside the copy: refused before anything.
  tcrun new-work.sh --base b1 --label j
  W=$(tail -n1 <<<"$OUT")
  tc_report
  : >"$W/library/master.db-journal"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a library already in use is refused"; has "$OUT" "the library is in use" "it says why"
  eq "$(marker state)" ready "nothing was marked"
}

case_tc_delete_runs_its_steps_and_marks() {
  tc_world
  tc_work
  : >"$TC/ctl/edit_answers"
  tcrun delete.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 2 "no ids is a usage error"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001 x-1
  eq "$RC" 2 "an id that is not a number is a usage error"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001 10001
  eq "$RC" 2 "an id given twice is a usage error"
  local before
  before=$(marker master_sha256)
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001 10002
  # The stub finds no track: the delete step is a mismatch.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "in_use: ok" "the in-use case is refused and checked first"
  has "$OUT" "again: ok" "the second delete runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker master_sha256)" "$before" "the digest as it was"
  eq "$(marker deletes)" 0 "nothing removed"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'delete-*' | wc -l)" 3 "one snapshot per step"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the delete acceptance" "it says why"
  # In use and not refused.
  tcrun new-work.sh --base b1 --label u
  W=$(tail -n1 <<<"$OUT")
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" deleting "the working copy stays marked deleting"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a working copy marked deleting is refused"; has "$OUT" "marked 'deleting'" "it says why"
  tcrun add.sh --work "$W" --tool "$TC/tool" --library-prefix /Volumes/T
  eq "$RC" 1 "and add.sh refuses it too"; has "$OUT" "marked 'deleting'" "named"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "removed nothing changed library/master.db" "it says why"
  eq "$(marker state)" deleting "and leaves deleting"
}

case_tc_edit_my_tag_steps_call_my_tags() {
  tc_world
  tc_accepted
  : >"$TC/ctl/my_tag_catalog"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "my-tags-category" "every step runs"
  local calls
  calls=$(grep '^my-tags ' "$TCR/stub-calls.log" | grep -v -- ' --list')
  eq "$(wc -l <<<"$calls")" 10 "one my-tags call per My Tag step (no base track in a copy base)"
  has "$calls" "^my-tags --db .* --id 101 --op add --path-map .* -- 700002\$" "the catalog's first tag added to the analysed WAV track"
  has "$calls" "--op remove .* -- 700003\$" "the second removed"
  has "$calls" "--op add .* -- 700002 700003\$" "both added"
  has "$calls" "--op replace .* --json --\$" "a replace with no tag"
  has "$calls" "--id 99999[0-9]* --op add" "an id no track has"
  has "$calls" "--op replace .* -- 700001\$" "a category's id"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'edit-*' | wc -l)" 23 "one snapshot per step"
  eq "$(marker state)" ready "each step marks ready again"
}

case_tc_playlist_runs_its_steps_and_marks() {
  tc_world
  tc_work
  : >"$TC/ctl/edit_answers"
  tcrun playlist.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 2 "no ids is a usage error"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 2 "one id is a usage error"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 x-1
  eq "$RC" 2 "an id that is not a number is a usage error"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10001
  eq "$RC" 2 "an id given twice is a usage error"
  eq "$(marker state)" ready "a usage error marks nothing"
  local before calls
  before=$(marker master_sha256)
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  # The stub makes nothing: every step after the in-use case is a mismatch,
  # and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "in-use: ok" "the in-use case is refused and checked first"
  has "$OUT" "delete-again" "every step runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker master_sha256)" "$before" "the digest as it was"
  eq "$(marker playlists)" 0 "no row written, none counted"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'playlist-*' | wc -l)" 19 "one snapshot per step"
  eq "$(stat -c %a "$W/snapshots/playlist-00-in-use")" 700 "snapshot folders are 0700"
  calls=$(grep '^playlist ' "$TCR/stub-calls.log" | grep -v ' list$')
  has "$calls" "create --name rbx-playlist Folder --folder\$" "a folder at the top"
  has "$calls" "create --name rbx-playlist First --parent 900001 --at 0\$" "a playlist at the first place of the folder the set made"
  has "$calls" "add --id 900001 -- 10001 10002\$" "the tracks added to the playlist the set made"
  has "$calls" "reorder --id 900001 -- 10002 10001\$" "and reordered"
  has "$calls" "remove --id 900001 -- 10002\$" "the first removed"
  has "$calls" "add --id 900001 -- 10001 999999999\$" "an add with an id no track has"
  has "$calls" "delete --id 900001\$" "the folder deleted"
  if [ -f "$W/reports/playlist-report.json" ] && [ -f "$W/reports/playlist-report.txt" ]; then pass; else fail "the report is written"; fi
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the playlist acceptance" "it says why"
  # An id that is no track: the set is not made, no step runs.
  tcrun new-work.sh --base b1 --label n
  W=$(tail -n1 <<<"$OUT")
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 99999
  eq "$RC" 1 "an id that is no track stops the run"; has "$OUT" "99999 is no track of this library" "it says why"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'playlist-*' | wc -l)" 0 "before any step"
}

case_tc_playlist_in_use_not_refused_or_a_refusal_that_writes() {
  tc_world
  tc_work
  : >"$TC/ctl/edit_answers"
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" playlisting "the working copy stays marked playlisting"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 1 "a working copy marked playlisting is refused"; has "$OUT" "marked 'playlisting'" "it says why"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "and delete.sh refuses it too"; has "$OUT" "marked 'playlisting'" "named"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "wrote no row changed library/master.db" "it says why"
  eq "$(marker state)" playlisting "and leaves playlisting"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  # A journal already beside the copy: refused before anything.
  tcrun new-work.sh --base b1 --label j
  W=$(tail -n1 <<<"$OUT")
  : >"$W/library/master.db-journal"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 1 "a library already in use is refused"; has "$OUT" "the library is in use" "it says why"
  eq "$(marker state)" ready "nothing was marked"
}

case_tc_new_work_makes_the_images() {
  tc_world
  tc_work
  local I="$W/images"
  eq "$(marker artworks)" 0 "no artwork edits yet"
  eq "$(marker reloads)" 0 "no reloads yet"
  eq "$(stat -c %a "$I")" 700 "images/ is 0700"
  eq "$(head -c 8 "$I/wide.png" | od -An -tx1 | tr -d ' \n')" 89504e470d0a1a0a "a PNG"
  eq "$(head -c 3 "$I/small.jpg" | od -An -tx1 | tr -d ' \n')" ffd8ff "a JPEG"
  if cmp -s "$I/small.jpg" "$I/UPPER.JPEG"; then pass; else fail "UPPER.JPEG is the JPEG"; fi
  if cmp -s "$I/wide.png" "$I/png-bytes.jpg"; then pass; else fail "png-bytes.jpg holds the PNG's bytes"; fi
  eq "$(readlink "$I/link.jpg")" small.jpg "link.jpg is a link to the JPEG"
  if [ -p "$I/fifo.jpg" ]; then pass; else fail "fifo.jpg is a FIFO"; fi
  eq "$(stat -c %s "$I/huge.png")" 33554433 "huge.png is 32 MiB and one byte"
  if [ "$(stat -c %b "$I/huge.png")" -lt 64 ]; then pass; else fail "huge.png is sparse"; fi
  eq "$(head -c 6 "$I/cover.gif")" GIF89a "cover.gif is a GIF"
  # A second fill writes nothing; an image that is not what it should be is named.
  local before
  before=$(stat -c '%n %i %Y' "$I"/* | sort)
  python3 -I -B "$TCS/lib/tc.py" gen-images "$I"
  eq "$?" 0 "a second fill passes"
  eq "$(stat -c '%n %i %Y' "$I"/* | sort)" "$before" "and writes nothing"
  printf 'x' >>"$I/small.jpg"
  OUT=$(python3 -I -B "$TCS/lib/tc.py" gen-images "$I" 2>&1)
  eq "$?" 1 "a changed image is refused"
  has "$OUT" "small.jpg is there, but is not the image it should be" "it says which"
}

case_tc_artwork_runs_its_steps_with_snapshots_and_marks() {
  tc_world
  tc_work
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "artwork.sh needs add.sh's report"; has "$OUT" "run add.sh first" "it says why"
  tcrun artwork.sh --work "$W" --tool "$TC/tool" --base-track x1
  eq "$RC" 2 "a base track that is not a number is a usage error"
  tc_report
  local before calls
  before=$(marker master_sha256)
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  # The stub reads no image and edits nothing: the steps that would write are
  # mismatches, and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "image-checks: MISMATCH" "the image checks run first"
  has "$OUT" "in-use: ok" "the in-use case is refused and checked"
  has "$OUT" "trap" "every step runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker master_sha256)" "$before" "the digest as it was"
  eq "$(marker artworks)" 0 "nothing written, none counted"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  eq "$(find "$W/library/share" -type l | wc -l)" 0 "the link in the share is removed"
  eq "$(ls -A "$W/trap")" "" "and trap/ is empty"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'artwork-*' | wc -l)" 8 "one snapshot per step"
  eq "$(stat -c %a "$W/snapshots/artwork-00-in-use")" 700 "snapshot folders are 0700"
  eq "$(find "$W/snapshots/artwork-07-trap/share" -type l | wc -l)" 1 "the trap's snapshot holds the link"
  calls=$(cat "$TCR/stub-calls.log")
  eq "$(grep -c '^artwork-check ' <<<"$calls")" 12 "the image check on each image, a relative and a missing path"
  has "$calls" "^artwork-check --image images/wide.png --json\$" "the relative path as given"
  eq "$(grep -c '^share-check ' <<<"$calls")" 2 "the share check first, and with the link"
  has "$calls" "^edit --db .* --id 101 --set artwork=$W/images/wide.png --json\$" "a set on the added WAV, the PNG"
  has "$calls" "^edit --db .* --id 102 --set artwork=$W/images/UPPER.JPEG " "UPPER.JPEG on the key track (a copy base)"
  has "$calls" "^edit --db .* --id 102 --set artwork= " "a clear of it"
  has "$calls" "--set artwork=$W/images/fifo.jpg --set artwork=$W/images/cover.gif --set artwork=images/wide.png --set artwork=$W/images/missing.png " "the refusals in one call"
  if [ -f "$W/reports/artwork-report.json" ] && [ -f "$W/reports/artwork-report.txt" ]; then pass; else fail "the report is written"; fi
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the artwork acceptance" "it says why"
  # The base track given; a working copy made before images/ and the
  # artworks= count: both are made, and the run is not taken for a second.
  tcrun new-work.sh --base b1 --label b
  W=$(tail -n1 <<<"$OUT")
  tc_report
  rm -rf "$W/images"
  sed -i '/^artworks=/d' "$W/.rbx-work"
  : >"$TCR/stub-calls.log"
  tcrun artwork.sh --work "$W" --tool "$TC/tool" --base-track 555
  hasnt "$OUT" "already ran" "a marker without an artworks= line is not taken for a run"
  if [ -p "$W/images/fifo.jpg" ] && [ -f "$W/images/wide.png" ]; then pass; else fail "images/ is made when missing"; fi
  has "$(cat "$TCR/stub-calls.log")" "^edit --db .* --id 555 --set artwork=$W/images/UPPER.JPEG " "UPPER.JPEG on the base track given"
  # A share an artwork set may not write into: stopped before any step.
  tcrun new-work.sh --base b1 --label s
  W=$(tail -n1 <<<"$OUT")
  tc_report
  : >"$TC/ctl/share_unsafe"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/share_unsafe"
  eq "$RC" 1 "an unsafe share stops the run"; has "$OUT" "not one an artwork set writes into" "it says why"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'artwork-*' | wc -l)" 0 "before any step"
}

case_tc_artwork_in_use_not_refused_or_a_refusal_that_writes() {
  tc_world
  tc_accepted
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" artworking "the working copy stays marked artworking"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a working copy marked artworking is refused"; has "$OUT" "marked 'artworking'" "it says why"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 1 "and playlist.sh refuses it too"; has "$OUT" "marked 'artworking'" "named"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  tc_report
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "an artwork edit that wrote nothing changed library/master.db" "it says why"
  eq "$(marker state)" artworking "and leaves artworking"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  # A journal already beside the copy: refused before anything.
  tcrun new-work.sh --base b1 --label j
  W=$(tail -n1 <<<"$OUT")
  tc_report
  : >"$W/library/master.db-journal"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a library already in use is refused"; has "$OUT" "the library is in use" "it says why"
  eq "$(marker state)" ready "nothing was marked"
  # Stopped while the link is in the share: the link goes too.
  tcrun new-work.sh --base b1 --label k
  W=$(tail -n1 <<<"$OUT")
  tc_report
  : >"$TC/ctl/kill_on_link"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/kill_on_link"
  eq "$RC" 143 "artwork.sh stopped by a signal while its link is in the share"
  eq "$(find "$W/library/share" -type l | wc -l)" 0 "the link is removed on the way out"
  eq "$(marker state)" artworking "the working copy stays marked artworking"
}

# tc_checker_artwork <dir> [mutation]: the reports of one artwork set step
# (the PNG on track 10, which showed no artwork), as artwork.sh leaves them.
tc_checker_artwork() {
  python3 -I -B - "$@" <<'PY'
import json, os, sys
d = sys.argv[1]
mutation = sys.argv[2] if len(sys.argv) > 2 else ""
os.makedirs(d, exist_ok=True)
def w(name, value):
    with open(os.path.join(d, name), "w") as f:
        json.dump(value, f)
def table(name, **parts):
    t = {"name": name, "columns_added": [], "columns_removed": [], "rows_added": [], "rows_removed": [], "rows_changed": []}
    t.update(parts)
    return t
moved = {"db": "2", "against": "1"}
counter = table("agentRegistry", rows_changed=[{"key": "localUpdateCount", "columns": {"int_1": moved, "updated_at": moved}}])
image = "/w/images/wide.png"
folder = "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21"
files = [{"path": f"{folder}/artwork.png", "size": 100, "sha256": "aa"},
         {"path": f"{folder}/artwork_m.jpg", "size": 50, "sha256": "bb"},
         {"path": f"{folder}/artwork_s.jpg", "size": 20, "sha256": "cc"}]
o = {"status": "edited", "id": "10", "field": "artwork", "value": image, "column": "ImagePath", "changed": True,
     "before": None, "after": files[0]["path"], "stored_before": None, "stored_after": files[0]["path"],
     "artwork_files": files}
step = {"index": 0, "name": "set", "kind": "set", "id": "10", "about": "a set", "values": [image],
        "expect": {"status": "edited", "changed": True, "image": "wide.png"}}
content = table("djmdContent", rows_changed=[{"key": "10", "row": {}, "columns": {
    "ImagePath": {"db": files[0]["path"], "against": None}, "rb_local_usn": moved, "updated_at": moved}}])
diff = {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [],
        "tables": [counter, content], "artwork": {"added": [dict(f, kind="file") for f in files],
                                                   "removed": [], "changed": []}}
share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"}
after = dict(share, **{f["path"].lstrip("/"): f["sha256"] for f in files})
sizes = {"artwork.png": (300, 100), "artwork_m.jpg": (240, 240), "artwork_s.jpg": (80, 80)}
back_files = [{"name": f["path"].rsplit("/", 1)[1], "kind": "file", "size": f["size"], "sha256": f["sha256"],
               "width": sizes[f["path"].rsplit("/", 1)[1]][0], "height": sizes[f["path"].rsplit("/", 1)[1]][1]}
              for f in files]
back = {"id": "10", "details": {"artwork_path": files[0]["path"]},
        "artwork": {"path": files[0]["path"], "folder": folder, "present": True, "files": back_files}}
images = {"wide.png": "aa", "fifo.jpg": "fifo"}
facts = {"format": "png", "size": 100, "sha256": "aa", "width": 300, "height": 100}
if mutation == "other-table":
    diff["tables"].append(table("djmdCue", rows_changed=[{"key": "c1", "row": {}, "columns": {"InMsec": moved}}]))
elif mutation == "other-column":
    content["rows_changed"][0]["columns"]["Title"] = moved
elif mutation == "other-row":
    content["rows_changed"].append({"key": "11", "row": {}, "columns": {"ImagePath": moved}})
elif mutation == "extra-file":
    after["PIONEER/Artwork/abc/x/artwork.png"] = "dd"
elif mutation == "old-file":
    share["PIONEER/Artwork/0aa/y/artwork.jpg"] = "ee"
elif mutation == "not-the-image":
    facts["sha256"] = "ff"
elif mutation == "small-size":
    back_files[1]["width"] = 239
elif mutation == "readback-path":
    back["details"]["artwork_path"] = None
elif mutation == "bad-path":
    o["after"] = o["stored_after"] = "/PIONEER/Artwork/abc/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png"
elif mutation == "images":
    images["wide.png"] = "00"
elif mutation == "kept":
    o["artwork_files_kept"] = []
elif mutation == "tree":
    diff["artwork"]["removed"] = [{"path": "/PIONEER/Artwork/0aa/y/artwork.jpg", "kind": "file"}]
w("plan.json", {"images": "/w/images", "tracks": {"added": "10", "base": "20"},
                "checks": [{"name": "wide.png", "path": image, "expect": "ok"}], "steps": [step]})
w("artwork-check-0.json", {"image": image, "status": "ok", "facts": facts})
w("artwork-0.json", {"outcomes": [o]})
w("artwork-0-quick.json", {"ok": True, "quick_check": ["ok"]})
w("artwork-0-diff.json", diff)
w("artwork-0-readback-before.json", {"tracks": [{"id": "10", "details": {"artwork_path": None}}]})
w("artwork-0-readback-after.json", {"tracks": [back]})
w("artwork-0-share-before.json", share)
w("artwork-0-share-after.json", after)
w("artwork-0-images-before.json", {"wide.png": "aa", "fifo.jpg": "fifo"})
w("artwork-0-images-after.json", images)
PY
}

case_tc_check_artwork_catches_what_an_artwork_set_may_not_change() {
  local d="$T/chk/artwork" m why out rc case
  tc_checker_artwork "$d/ok"
  out=$(python3 -I -B "$TCS/lib/tc.py" check-artwork "$d/ok/plan.json" 0 "$d/ok" 2>&1); rc=$?
  eq "$rc" 0 "check-artwork passes the set as made ($out)"
  # <mutation>:<what check-artwork must say>
  for case in "other-table:djmdCue changed: an artwork edit may not change it" \
    "other-column:\['ImagePath', 'Title', 'rb_local_usn', 'updated_at'\] changed" \
    "other-row:rows \['10', '11'\] changed" \
    "extra-file:the share's new files are" "old-file:files of the share changed or went" \
    "not-the-image:artwork.png is not the image byte for byte" \
    "small-size:artwork_m.jpg is 239x240, expected 240x240" \
    "readback-path:the track reads back artwork_path None" \
    "bad-path:is not /PIONEER/Artwork/<b>/<uuid>/artwork.png" \
    "images:a file under images/ changed" "kept:artwork_files_kept \[\], the old files are None" \
    "tree:the diff's artwork tree"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_artwork "$d/$m" "$m"
    out=$(python3 -I -B "$TCS/lib/tc.py" check-artwork "$d/$m/plan.json" 0 "$d/$m" 2>&1); rc=$?
    eq "$rc" 1 "check-artwork catches $m ($out)"
    has "$out" "$why" "and says why ($m)"
  done
}

# tc_reload_ready: a working copy with a passing add report, key rows in the
# stub's library, and the stub adding what it is given.
tc_reload_ready() {
  tc_accepted
  echo add >"$TC/ctl/add_mode"
}

# tc_no_watcher: no inotify watch of W's left running.
tc_no_watcher() {
  eq "$(pgrep -fc "tc\.py watch $W/")" 0 "no watch left running ($1)"
}

case_tc_reload_runs_its_steps_with_snapshots_and_marks() {
  tc_world
  tc_reload_ready
  tcrun reload.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 2 "no ids is a usage error"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001 x-1
  eq "$RC" 2 "an id that is not a number is a usage error"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001 10001
  eq "$RC" 2 "an id given twice is a usage error"
  eq "$(marker state)" ready "a usage error marks nothing"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001 10002
  # The stub reloads nothing: every step that would write is a mismatch,
  # and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "in-use: ok" "the in-use case is refused and checked first"
  has "$OUT" "unreachable-10002: ok" "each id given is refused file_unreachable"
  has "$OUT" "unknown" "every step runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker adds)" 2 "the two reload files added"
  eq "$(marker reloads)" 0 "nothing reloaded, none counted"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  eq "$(cd "$W/audio/reload" && ls)" $'rbx key.aiff\nrbx reload.aiff' "the two files in audio/reload/"
  eq "$(head -c 4 "$W/audio/reload/rbx reload.aiff")" FORM "an AIFF"
  has "$(cat "$W/reports/reload-manifest.json")" '"other": "8A"' "the key track spells Am the other way"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'reload-*' | wc -l)" 8 "one snapshot per step"
  eq "$(tc_py_field "$W/reports/reload-watch.json" events)" "[]" "the watch saw no write"
  tc_no_watcher "after a run"
  local calls
  calls=$(cat "$TCR/stub-calls.log")
  has "$calls" "^add --db .* --row-only --json -- $W/audio/reload/rbx reload.aiff\$" "added with no path map"
  has "$calls" "^edit --db .* --id 800001 --set title=rbx-reload edited title --set artist=rbx-reload Edited Artist --set genre=rbx-reload Edited Genre " "the edits before a reload"
  has "$calls" "^edit --db .* --id 800001 --set artwork= " "the clear before a reload"
  has "$calls" "^reload-tags --db .* --id 800002 --path-map /Volumes/T=$W/audio --json\$" "the key track, the map for the messages"
  has "$calls" "^reload-tags --db .* --id 999999999 " "an id no track has"
  if [ -f "$W/reports/reload-report.json" ] && [ -f "$W/reports/reload-report.txt" ]; then pass; else fail "the report is written"; fi
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the reload acceptance" "it says why"
  # No key the reload set can spell two ways: stopped before any step.
  tcrun new-work.sh --base b1 --label k
  W=$(tail -n1 <<<"$OUT")
  rm "$TC/ctl/key_rows"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a library with no key row stops the run"; has "$OUT" "holds no key by a name" "it says why"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'reload-*' | wc -l)" 0 "before any step"
  tc_no_watcher "a run stopped before its watch"
}

tc_py_field() { python3 -I -B "$TCS/lib/tc.py" field "$1" "$2"; }

case_tc_reload_in_use_not_refused_or_a_refusal_that_writes() {
  tc_world
  tc_reload_ready
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" reloading "the working copy stays marked reloading"
  tc_no_watcher "a run stopped by a check"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a working copy marked reloading is refused"; has "$OUT" "marked 'reloading'" "it says why"
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "and artwork.sh refuses it too"; has "$OUT" "marked 'reloading'" "named"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "a refused reload changed library/master.db" "it says why"
  eq "$(marker state)" reloading "and leaves reloading"
  # An add that does not add: stopped, marked adding.
  tcrun new-work.sh --base b1 --label a
  W=$(tail -n1 <<<"$OUT")
  rm "$TC/ctl/add_mode"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a reload file not added stops the run"; has "$OUT" "did not add it" "it says why"
  eq "$(marker state)" adding "and leaves adding"
  # Stopped by a signal during the in-use case: the file and the watch go.
  tcrun new-work.sh --base b1 --label s
  W=$(tail -n1 <<<"$OUT")
  echo add >"$TC/ctl/add_mode"
  : >"$TC/ctl/kill_in_use"
  tcrun reload.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/kill_in_use"
  eq "$RC" 143 "reload.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed on the way out"; fi
  tc_no_watcher "a run stopped by a signal"
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
}

# tc_checker_reload <dir> [mutation]: the reports of one reload step (the
# reload track after its title was edited), as reload.sh leaves them.
tc_checker_reload() {
  python3 -I -B - "$@" <<'PY'
import json, os, sys
d = sys.argv[1]
mutation = sys.argv[2] if len(sys.argv) > 2 else ""
os.makedirs(d, exist_ok=True)
def w(name, value):
    with open(os.path.join(d, name), "w") as f:
        json.dump(value, f)
def table(name, **parts):
    t = {"name": name, "columns_added": [], "columns_removed": [], "rows_added": [], "rows_removed": [], "rows_changed": []}
    t.update(parts)
    return t
moved = {"db": "2", "against": "1"}
counter = table("agentRegistry", rows_changed=[{"key": "localUpdateCount", "columns": {"int_1": moved, "updated_at": moved}}])
tags = {"title": "rbx reload track", "artist": "A", "album": "B", "genre": "G", "comment": "c", "key": "Am"}
track = {"name": "reload", "id": "80", "file": "/w/audio/reload/rbx reload.aiff", "tags": tags, "cover": None,
         "cover_size": None}
step = {"index": 0, "name": "after-edits", "kind": "reload", "id": "80", "track": "reload", "about": "a reload",
        "expect": {"status": "reloaded", "changed": True, "cover": "kept", "new_rows": [], "columns": ["Title"]}}
o = {"status": "reloaded", "id": "80", "file": track["file"], "stored_path": track["file"], "changed": True,
     "columns_written": 6, "changes": [{"column": "Title", "before": "edited", "after": "rbx reload track"}],
     "new_rows": [], "cover": "kept", "artwork_files": []}
content = table("djmdContent", rows_changed=[{"key": "80", "row": {}, "columns": {
    "Title": {"db": "rbx reload track", "against": "edited"}, "rb_local_usn": moved, "updated_at": moved}}])
diff = {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [],
        "tables": [counter, content], "artwork": {"added": [], "removed": [], "changed": []}}
details = dict(tags)
facts = {"size": 10, "mtime_ns": 1, "ctime_ns": 1, "inode": 7, "links": 1, "sha256": "aa"}
after = dict(facts)
share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"}
if mutation == "other-column":
    content["rows_changed"][0]["columns"]["DJPlayCount"] = moved
elif mutation == "unnamed-change":
    content["rows_changed"][0]["columns"]["Commnt"] = {"db": "c", "against": "x"}
elif mutation == "usn-still":
    del content["rows_changed"][0]["columns"]["rb_local_usn"]
elif mutation == "lookup-row":
    diff["tables"].append(table("djmdArtist", rows_added=[{"ID": "5", "Name": "Z"}]))
elif mutation == "renamed-row":
    diff["tables"].append(table("djmdGenre", rows_changed=[{"key": "3", "row": {}, "columns": {"Name": moved}}]))
elif mutation == "other-table":
    diff["tables"].append(table("djmdCue", rows_added=[{"ID": "c"}]))
elif mutation == "file":
    after["mtime_ns"] = 2
elif mutation == "readback":
    details["genre"] = "edited genre"
elif mutation == "share":
    share = dict(share, **{"PIONEER/Artwork/abc/u/artwork.jpg": "ff"})
elif mutation == "written":
    o["columns_written"] = 0
w("plan.json", {"key": {"name": "Am", "other": "8A"}, "tracks": {"reload": track}, "given": [], "unknown": "9",
                "prefix": None, "audio": "/w/audio", "steps": [step]})
w("reload-0.json", {"outcome": o})
w("reload-0-quick.json", {"ok": True, "quick_check": ["ok"]})
w("reload-0-diff.json", diff)
w("reload-0-readback-after.json", {"tracks": [{"id": "80", "details": details}]})
w("reload-0-share-before.json", {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"})
w("reload-0-share-after.json", share)
w("reload-0-file-reload-before.json", facts)
w("reload-0-file-reload-after.json", after)
PY
}

case_tc_check_reload_catches_what_a_reload_may_not_change() {
  local d="$T/chk/reload" m why out rc case
  tc_checker_reload "$d/ok"
  out=$(python3 -I -B "$TCS/lib/tc.py" check-reload "$d/ok/plan.json" 0 "$d/ok" 2>&1); rc=$?
  eq "$rc" 0 "check-reload passes the reload as made ($out)"
  # <mutation>:<what check-reload must say>
  for case in "other-column:\['DJPlayCount'\] changed, not in the reload set" \
    "unnamed-change:\['Commnt', 'Title'\] changed, the outcome names \['Title'\]" \
    "usn-still:rb_local_usn did not move" \
    "lookup-row:lookup rows made \[('djmdArtist', '5', 'Z')\], the outcome's new_rows \[\]" \
    "renamed-row:djmdGenre: a row there before changed or went" \
    "other-table:djmdCue changed: a reload may not change it" \
    "file:rbx reload.aiff changed" "readback:genre reads back as 'edited genre'" \
    "share:the share folder changed, but no cover was filed" "written:columns_written is 0"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_reload "$d/$m" "$m"
    out=$(python3 -I -B "$TCS/lib/tc.py" check-reload "$d/$m/plan.json" 0 "$d/$m" 2>&1); rc=$?
    eq "$rc" 1 "check-reload catches $m ($out)"
    has "$out" "$why" "and says why ($m)"
  done
}

case_tc_cues_runs_its_steps_with_snapshots_and_marks() {
  tc_world
  tc_work
  : >"$TC/ctl/edit_answers"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 2 "two ids is a usage error"
  tcrun cues.sh --work "$W" --tool "$TC/tool" x-1
  eq "$RC" 2 "an id that is not a number is a usage error"
  tcrun cues.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "no id and no add.sh report"; has "$OUT" "give the track the cue set takes" "it says why"
  eq "$(marker state)" ready "nothing was marked"
  tcrun new-work.sh --base b1 --label c
  W=$(tail -n1 <<<"$OUT")
  tc_report
  local before calls
  before=$(marker master_sha256)
  tcrun cues.sh --work "$W" --tool "$TC/tool"
  # The stub edits nothing: every step after the in-use case and the
  # refusals is a mismatch, and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "in-use: ok" "the in-use case is refused and checked first"
  has "$OUT" "unknown-cue" "every step runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(cat "$W/reports/cue-ids.txt")" 101 "add.sh's analysed WAV, when no track is given"
  eq "$(marker state)" ready "each step marks ready again"
  eq "$(marker master_sha256)" "$before" "the digest as it was"
  eq "$(marker cues)" 0 "no row written, none counted"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  # Five free pads (A to E), seven memory fills, no length (no past-end
  # step): 48 steps.
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'cue-*' | wc -l)" 48 "one snapshot per step"
  eq "$(stat -c %a "$W/snapshots/cue-00-in-use")" 700 "snapshot folders are 0700"
  calls=$(grep '^cue ' "$TCR/stub-calls.log")
  has "$calls" "add --id 101 --pad A --at 2000\$" "the in-use case and the first hot cue on A"
  has "$calls" "add --id 101 --pad D --at 4000\$" "a hot cue on D, C left free"
  has "$calls" "add --id 101 --pad memory --at 6015\$" "a memory cue 15 ms after the first"
  has "$calls" "pad --cue 900101 --pad A\$" "a pad move names the cue an add made"
  has "$calls" "loop --id 101 --pad memory --in 7000 --out 7500 --beats 4\$" "a memory loop of (4, 1)"
  has "$calls" "loop --id 101 --pad memory --in 8000 --out 8500 --beats 1/2\$" "and of (1, 2)"
  has "$calls" "loop --id 101 --pad memory --in 7015 --out 7515 --beats 4\$" "the first 15 ms later at both ends"
  has "$calls" "loop --id 101 --pad C --in [0-9]* --out [0-9]*\$" "a hot loop on C, no beats"
  has "$calls" "loop --id 101 --pad E .* --beats 3/2\$" "a beat length of (3, 2)"
  has "$calls" "active-loop --cue 900101 --state on\$" "the Active Loop on a loop the set made"
  has "$(grep '^cues ' "$TCR/stub-calls.log")" "--cue 900101 --json\$" "the cue an outcome names, read on its own"
  has "$calls" "add --id 101 --pad Q --at" "a letter past P"
  has "$calls" "color --cue 900101 --color 22\$" "the picker's tenth color, from the survey"
  has "$calls" "color --cue 900101 --color 2\$" "a hot color outside the picker"
  has "$calls" "comment --cue 4294967295 --comment" "a cue id the survey says no row has"
  eq "$(grep -c '^comment --cue 900101 --comment rbx-cue$' <<<"$calls")" 0 "a comment's line break reaches the tool"
  eq "$(grep -c '^cue-survey ' "$TCR/stub-calls.log")" 2 "the survey before and after the set"
  if [ -f "$W/reports/cue-report.json" ] && [ -f "$W/reports/cue-report.txt" ]; then pass; else fail "the report is written"; fi
  has "$(cat "$W/reports/cue-report.txt")" "survey before the set: 0 tracks with cues" "the report gives the survey"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 101
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the cue acceptance" "it says why"
  # An id that is no track: the set is not made, no step runs.
  tcrun new-work.sh --base b1 --label n
  W=$(tail -n1 <<<"$OUT")
  tcrun cues.sh --work "$W" --tool "$TC/tool" 99999
  eq "$RC" 1 "an id that is no track stops the run"; has "$OUT" "99999 is no live track of this library" "it says why"
  eq "$(find "$W/snapshots" -mindepth 1 -maxdepth 1 -name 'cue-*' | wc -l)" 0 "before any step"
}

case_tc_cues_in_use_not_refused_or_a_refusal_that_writes() {
  tc_world
  tc_work
  : >"$TC/ctl/edit_answers"
  echo ignore_journal >"$TC/ctl/write_mode"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "an in-use library that is not refused stops the run"
  has "$OUT" "in-use case was not refused" "it says why"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed after its case"; fi
  eq "$(marker state)" cueing "the working copy stays marked cueing"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a working copy marked cueing is refused"; has "$OUT" "marked 'cueing'" "it says why"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "and delete.sh refuses it too"; has "$OUT" "marked 'cueing'" "named"
  # A refusal that changes master.db.
  tcrun new-work.sh --base b1 --label r
  W=$(tail -n1 <<<"$OUT")
  echo refuse_and_change >"$TC/ctl/write_mode"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/write_mode"
  eq "$RC" 1 "a refusal that changes master.db stops the run"
  has "$OUT" "wrote no row changed library/master.db" "it says why"
  eq "$(marker state)" cueing "and leaves cueing"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "the in-use file is removed"; fi
  # A journal already beside the copy: refused before anything.
  tcrun new-work.sh --base b1 --label j
  W=$(tail -n1 <<<"$OUT")
  : >"$W/library/master.db-journal"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 1 "a library already in use is refused"; has "$OUT" "the library is in use" "it says why"
  eq "$(marker state)" ready "nothing was marked"
  # Stopped by a signal in the in-use case: the file goes however it ends.
  tcrun new-work.sh --base b1 --label k
  W=$(tail -n1 <<<"$OUT")
  : >"$TC/ctl/kill_in_use"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  rm "$TC/ctl/kill_in_use"
  eq "$RC" 143 "cues.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "cues.sh removes the in-use file on the way out"; fi
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
}

# tc_checker_cue <dir> [mutation]: the reports of one cue step (the hot cue
# on D moved to A, the cues on A and B shifted), as cues.sh leaves them.
tc_checker_cue() {
  python3 -I -B - "$@" <<'PY'
import json, os, sys
d = sys.argv[1]
mutation = sys.argv[2] if len(sys.argv) > 2 else ""
os.makedirs(d, exist_ok=True)
def w(name, value):
    with open(os.path.join(d, name), "w") as f:
        json.dump(value, f)
def table(name, **parts):
    t = {"name": name, "columns_added": [], "columns_removed": [], "rows_added": [], "rows_removed": [], "rows_changed": []}
    t.update(parts)
    return t
def cue(i, pad, at):
    return {"schema_version": 1, "id": i, "kind": "hot", "pad": pad, "position_ms": at, "end_ms": None,
            "active_loop": False, "beats": None, "color": None, "color_name": None, "color_rgb": None, "comment": ""}
moved = {"db": "2", "against": "1"}
counter = table("agentRegistry", rows_changed=[{"key": "localUpdateCount", "columns": {"int_1": moved, "updated_at": moved}}])
def kind(key, was, now, track="7"):
    return {"key": key, "row": {"ID": key, "ContentID": track, "Kind": now},
            "columns": {"Kind": {"db": now, "against": was}, "rb_local_usn": moved, "updated_at": moved}}
rows = [kind("14", "5", "1"), kind("11", "1", "2"), kind("12", "2", "3")]
cues = table("djmdCue", rows_changed=rows)
diff = {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [],
        "tables": [counter, cues], "artwork": {"added": [], "removed": [], "changed": []}}
before = [cue("11", "A", 2000), cue("12", "B", 3000), cue("14", "D", 4000)]
after = [cue("11", "B", 2000), cue("12", "C", 3000), cue("14", "A", 4000)]
o = {"status": "edited", "op": "pad", "track": {"id": "7", "title": "t"}, "cue": "14", "changed": True, "rows": 3,
     "before": before[2], "after": after[2], "overridden_checks": None,
     "shifted": [{"cue": "11", "from": "A", "to": "B"}, {"cue": "12", "from": "B", "to": "C"}]}
step = {"index": 0, "name": "pad-move", "about": "a pad move", "args": ["pad", "--cue", "14", "--pad", "A"],
        "expect": {"status": "edited", "changed": True}}
share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"}
back = [dict(c) for c in after]
if mutation == "other-track":
    rows.append(kind("90", "1", "2", track="99"))
    o["rows"] = 4
elif mutation == "other-column":
    rows[1]["columns"]["Comment"] = {"db": "x", "against": ""}
elif mutation == "unshifted":
    after[1]["pad"] = "B"
    back[1]["pad"] = "B"
elif mutation == "shifted-claim":
    o["shifted"] = o["shifted"][:1]
elif mutation == "rows":
    o["rows"] = 2
elif mutation == "other-table":
    diff["tables"].append(table("djmdContent", rows_changed=[{"key": "7", "row": {}, "columns": {"Title": moved}}]))
elif mutation == "share":
    share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "22"}
elif mutation == "readback":
    back[0]["comment"] = "x"
elif mutation == "kind":
    rows[1]["columns"]["Kind"]["db"] = "3"
elif mutation == "before":
    o["before"] = dict(before[2], pad="C")
one = {"cue": "14", "track": "7", "info": after[2]}
if mutation == "one-cue":
    one["track"] = "8"
w("plan.json", {"track": "7", "title": "t", "length_ms": 0, "unknown_cue": "9", "pads": list("ABCDE"),
                "start": [], "steps": [step]})
w("cue-0.json", {"outcome": o})
w("cue-0-quick.json", {"ok": True, "quick_check": ["ok"]})
w("cue-0-diff.json", diff)
w("cue-0-cues-before.json", {"track": "7", "cues": before})
w("cue-0-cues-after.json", {"track": "7", "cues": after})
w("cue-0-readback.json", {"tracks": [{"id": "7", "details": {"title": "t"}, "cues": back}]})
w("cue-0-share-before.json", {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"})
w("cue-0-share-after.json", share)
w("cue-0-cue.json", one)
PY
}

case_tc_check_cue_catches_what_a_cue_edit_may_not_change() {
  local d="$T/chk/cue" m why out rc case
  tc_checker_cue "$d/ok"
  out=$(python3 -I -B "$TCS/lib/tc.py" check-cue "$d/ok/plan.json" 0 "$d/ok" 2>&1); rc=$?
  eq "$rc" 0 "check-cue passes the pad move as made ($out)"
  # <mutation>:<what check-cue must say>
  for case in "other-track:djmdCue 90: a row of track 99 written" \
    "other-column:\['Comment', 'Kind', 'rb_local_usn', 'updated_at'\] changed, only \['Kind'\] may" \
    "unshifted:the track's cues read" \
    "shifted-claim:the cues between the pads were" \
    "rows:rows 2, the diff shows 3 rows written" \
    "other-table:djmdContent changed: a cue edit may not change it" \
    "share:the share folder changed" \
    "readback:the read-back's cues are not the cues read after the step" \
    "kind:its pad is B" "before:the read before the step gives" \
    "one-cue:cue 14 reads on its own as"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_cue "$d/$m" "$m"
    out=$(python3 -I -B "$TCS/lib/tc.py" check-cue "$d/$m/plan.json" 0 "$d/$m" 2>&1); rc=$?
    eq "$rc" 1 "check-cue catches $m ($out)"
    has "$out" "$why" "and says why ($m)"
  done
}

case_tc_pack_refuses_an_edited_or_deleted_working_copy() {
  tc_world
  tc_work
  echo '{"ok": true, "tracks": []}' >"$W/reports/accept-report.json"
  local mark
  # Each mark on its own refuses, before anything is packed.
  for mark in edits=1 deletes=2 playlists=3 artworks=4 reloads=5 cues=6 usb_exports=7 snapshots \
    reports/edit-plan.json reports/delete-ids.txt reports/playlist-ids.txt reports/artwork-plan.json \
    reports/reload-ids.txt reports/cue-ids.txt reports/usb-manifest.json; do
    case $mark in
      *=*) tc_marker_set_here "${mark%%=*}" "${mark#*=}" ;;
      snapshots) mkdir "$W/snapshots" ;;
      *) : >"$W/$mark" ;;
    esac
    tcrun pack.sh --work "$W"
    eq "$RC" 1 "pack.sh refuses a working copy with $mark"
    has "$OUT" "was edited or had tracks deleted" "it says why ($mark)"
    if [ ! -e "$W/outbox" ]; then pass; else fail "no outbox ($mark)"; fi
    case $mark in
      *=*) tc_marker_set_here "${mark%%=*}" 0 ;;
      snapshots) rmdir "$W/snapshots" ;;
      *) rm "$W/$mark" ;;
    esac
  done
  # A count that is not a number is refused as such.
  tc_marker_set_here edits x
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "a count that is not a number is refused"; has "$OUT" "edits=x, which is not a count" "named"
  # An older marker with no counts is 0: past the edit marks.
  sed -i '/^edits=/d; /^deletes=/d; /^playlists=/d; /^artworks=/d; /^reloads=/d; /^cues=/d; /^usb_exports=/d' \
    "$W/.rbx-work"
  tcrun pack.sh --work "$W"
  hasnt "$OUT" "was edited" "a marker without counts is not refused as edited"
  hasnt "$OUT" "not a count" "nor as malformed"
}

# tc_marker_set_here <key> <value>: sets a marker line of W, as the scripts do.
tc_marker_set_here() {
  local body
  body=$(grep -v "^$1=" "$W/.rbx-work"; printf '%s=%s\n' "$1" "$2")
  printf '%s\n' "$body" >"$W/.rbx-work"
}

case_tc_edit_older_marker_without_counts() {
  tc_world
  tc_accepted
  sed -i '/^edits=/d; /^deletes=/d' "$W/.rbx-work"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  hasnt "$OUT" "already ran" "a marker without an edits= line is not taken for a run"
  has "$OUT" "in-use (1 of 1): ok" "the set runs"
  eq "$(marker state)" ready "and marks ready"
  tcrun new-work.sh --base b1 --label d
  W=$(tail -n1 <<<"$OUT")
  sed -i '/^deletes=/d' "$W/.rbx-work"
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  hasnt "$OUT" "already ran" "nor a marker without a deletes= line"
  has "$OUT" "in_use: ok" "the delete runs"
  tcrun new-work.sh --base b1 --label p
  W=$(tail -n1 <<<"$OUT")
  sed -i '/^playlists=/d' "$W/.rbx-work"
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  hasnt "$OUT" "already ran" "nor a marker without a playlists= line"
  has "$OUT" "in-use: ok" "the playlist set runs"
  eq "$(marker state)" ready "and marks ready"
  tcrun new-work.sh --base b1 --label c
  W=$(tail -n1 <<<"$OUT")
  sed -i '/^cues=/d' "$W/.rbx-work"
  tcrun cues.sh --work "$W" --tool "$TC/tool" 10001
  hasnt "$OUT" "already ran" "nor a marker without a cues= line"
  has "$OUT" "in-use: ok" "the cue set runs"
  eq "$(marker state)" ready "and marks ready"
}

case_tc_edit_key_tag_file_must_be_under_audio() {
  tc_world
  tc_work
  mkdir -p "$TC/music"
  printf 'not audio\n' >"$TC/music/x.aiff"
  local target label sum want
  for label in library link outside; do
    tcrun new-work.sh --base b1 --label "k-$label"
    W=$(tail -n1 <<<"$OUT")
    tc_report
    case $label in
      library) target="$W/library/master.db"; want="not under the working copy's audio/" ;;
      link) ln -s "$TC/music/x.aiff" "$W/audio/link.aiff"; target="$W/audio/link.aiff"; want="is outside the test-copy root" ;;
      outside) target="$TC/music/x.aiff"; want="is outside the test-copy root" ;;
    esac
    sum=$(sha256sum <"$(realpath "$target")")
    printf '%s\n' "$target" >"$TC/ctl/key_local_path"
    : >"$TCR/stub-calls.log"
    tcrun edit.sh --work "$W" --tool "$TC/tool"
    eq "$RC" 1 "a key tag file $label is refused"
    has "$OUT" "$want" "it says why ($label)"
    eq "$(sha256sum <"$(realpath "$target")")" "$sum" "the file is unchanged ($label)"
    eq "$(grep -c '^write-key' "$TCR/stub-calls.log")" 0 "write-key is never called ($label)"
    has "$(cat "$TCR/stub-calls.log")" "^edit .*--set key=" "a key edit ran first ($label)"
  done
  rm "$TC/ctl/key_local_path"
}

# tc_checker_files <kind> <dir> [mutation]: a step's reports as edit.sh
# (kind edit) or delete.sh (kind delete) leaves them, each within what the
# call may change, then the mutation named.
tc_checker_files() {
  python3 -I -B - "$@" <<'PY'
import json, os, sys
kind, d = sys.argv[1], sys.argv[2]
mutation = sys.argv[3] if len(sys.argv) > 3 else ""
os.makedirs(d, exist_ok=True)
def w(name, value):
    with open(os.path.join(d, name), "w") as f:
        json.dump(value, f)
def table(name, **parts):
    t = {"name": name, "columns_added": [], "columns_removed": [], "rows_added": [], "rows_removed": [], "rows_changed": []}
    t.update(parts)
    return t
moved = {"db": "2", "against": "1"}
counter = table("agentRegistry", rows_changed=[{"key": "localUpdateCount", "columns": {"int_1": moved, "updated_at": moved}}])
share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"}
if kind == "edit":
    w("plan.json", {"steps": [{"index": 0, "name": "genre", "kind": "edit", "id": "10", "about": "a genre",
        "sets": [{"field": "genre", "value": "G", "expect": {"status": "edited", "changed": True}}],
        "new_rows": {"djmdGenre": 1}, "identical": False}]})
    w("edit-0.json", {"outcomes": [{"status": "edited", "id": "10", "field": "genre", "value": "G", "column": "GenreID",
        "changed": True, "before": None, "after": "G", "stored_before": None, "stored_after": "77", "local_path": "/x"}]})
    w("edit-0-quick.json", {"ok": True, "quick_check": ["ok"]})
    w("edit-0-readback.json", {"tracks": [{"id": "10", "details": {"genre": "G"}}]})
    content = table("djmdContent", rows_changed=[{"key": "10", "row": {}, "columns": {
        "GenreID": {"db": "77", "against": None}, "rb_local_usn": moved, "updated_at": moved}}])
    genre = table("djmdGenre", rows_added=[{"ID": "77", "Name": "G"}])
    diff = {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "tables": [counter, content, genre],
            "analysis": [{"id": "10", "path": {"db": "/p", "against": "/p"}, "files": [{"extension": "DAT", "same": True}]}]}
    after = dict(share)
    row = content["rows_changed"][0]["columns"]
    if mutation == "other-table":
        diff["tables"].append(table("djmdCue", rows_changed=[{"key": "c1", "row": {}, "columns": {"InMsec": moved}}]))
    elif mutation == "other-row":
        content["rows_changed"].append({"key": "11", "row": {}, "columns": {"Title": moved}})
    elif mutation == "unedited-column":
        row["Title"] = moved
    elif mutation == "usn-still":
        del row["rb_local_usn"]
    elif mutation == "updated-at-still":
        del row["updated_at"]
    elif mutation == "extra-lookup-row":
        genre["rows_added"].append({"ID": "78", "Name": "G"})
    elif mutation == "unnamed-lookup-row":
        genre["rows_added"] = [{"ID": "78", "Name": "H"}]
    elif mutation == "other-counter-row":
        counter["rows_changed"].append({"key": "other", "columns": {"int_1": moved}})
    elif mutation == "analysis-files":
        diff["analysis"][0]["files"][0]["same"] = False
    elif mutation == "share":
        after["PIONEER/USBANLZ/a/ANLZ0000.DAT"] = "12"
    w("edit-0-diff.json", diff)
    w("edit-0-share-before.json", share)
    w("edit-0-share-after.json", after)
else:
    with open(os.path.join(d, "ids.txt"), "w") as f:
        f.write("10\n20\n")
    tracks = [{"id": "10", "title": "t10", "stored_path": "/s10", "local_path": "/s10", "analysis_path": None,
               "artwork_path": None, "playlists": [{"id": "P1", "name": "P1", "path": ["P1"]}]},
              {"id": "20", "title": "t20", "stored_path": "/s20", "local_path": "/s20", "analysis_path": None,
               "artwork_path": None, "playlists": []}]
    outcome = {"status": "deleted", "tracks": tracks, "not_found": [], "rows": 3}
    w("delete-0-before.json", {"tracks": [
        {"id": t["id"], "details": {"title": t["title"], "playlists": t["playlists"]},
         "row": {"folder_path": t["stored_path"], "analysis_data_path": None}} for t in tracks]})
    w("delete-0-readback.json", {"tracks": [{"id": "10", "error": "no such track"}, {"id": "20", "error": "no such track"}]})
    w("delete-0-quick.json", {"ok": True, "quick_check": ["ok"]})
    tomb = lambda: {"rb_local_deleted": {"db": "1", "against": "0"}, "rb_local_usn": moved, "updated_at": moved}
    content = table("djmdContent", rows_changed=[{"key": i, "row": {}, "columns": tomb()} for i in ("10", "20")])
    e1 = {"key": "e1", "columns": tomb(), "row": {"PlaylistID": "P1", "ContentID": "10", "TrackNo": "2"}}
    e2 = {"key": "e2", "columns": {"TrackNo": {"db": "2", "against": "3"}, "rb_local_usn": moved, "updated_at": moved},
          "row": {"PlaylistID": "P1", "ContentID": "30", "TrackNo": "2"}}
    e3 = {"key": "e3", "columns": {"TrackNo": {"db": "3", "against": "4"}, "rb_local_usn": moved, "updated_at": moved},
          "row": {"PlaylistID": "P1", "ContentID": "31", "TrackNo": "3"}}
    entries = table("djmdSongPlaylist", rows_changed=[e1, e2, e3])
    diff = {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [],
            "tables": [counter, content, entries]}
    after = dict(share)
    if mutation == "history-row":
        diff["tables"].append(table("djmdSongHistory", rows_changed=[{"key": "h1", "row": {}, "columns": {"rb_local_deleted": moved}}]))
    elif mutation == "other-playlist":
        entries["rows_changed"].append({"key": "e4", "columns": dict(e2["columns"]),
                                        "row": {"PlaylistID": "P2", "ContentID": "40", "TrackNo": "2"}})
    elif mutation == "other-columns":
        e2["columns"]["UUID"] = moved
    elif mutation == "not-tombstoned":
        e1["columns"]["rb_local_deleted"] = {"db": "0", "against": "0"}
    elif mutation == "entry-missing":
        entries["rows_changed"].remove(e1)
    elif mutation == "rows":
        outcome["rows"] = 4
    elif mutation == "share":
        after["PIONEER/USBANLZ/a/ANLZ0000.DAT"] = "12"
    elif mutation == "renumbered-wrong":
        e3["columns"]["TrackNo"] = {"db": "4", "against": "4"}
        e3["row"]["TrackNo"] = "4"
    elif mutation == "renumbered-twice":
        e2["columns"]["TrackNo"] = {"db": "1", "against": "3"}
        e2["row"]["TrackNo"] = "1"
    w("delete-0.json", {"outcome": outcome})
    w("delete-0-diff.json", diff)
    w("delete-0-share-before.json", share)
    w("delete-0-share-after.json", after)
PY
}

# tc_checker_more <kind> <dir> [mutation]: as tc_checker_files, for the
# steps the more-edits round adds: an analysis-lock edit written on no
# change (kind lock) and a My Tag replace (my_tags), as edit.sh leaves
# them; a playlist's track removed (playlist) and a folder deleted with a
# folder and two playlists under it (playlist-delete), as playlist.sh
# leaves them.
tc_checker_more() {
  python3 -I -B - "$@" <<'PY'
import json, os, sys
kind, d = sys.argv[1], sys.argv[2]
mutation = sys.argv[3] if len(sys.argv) > 3 else ""
os.makedirs(d, exist_ok=True)
def w(name, value):
    with open(os.path.join(d, name), "w") as f:
        json.dump(value, f)
def table(name, **parts):
    t = {"name": name, "columns_added": [], "columns_removed": [], "rows_added": [], "rows_removed": [], "rows_changed": []}
    t.update(parts)
    return t
def diff_of(*tables):
    return {"identical": False, "tables_only_in_db": [], "tables_only_in_against": [], "analysis": [], "tables": list(tables)}
moved = {"db": "2", "against": "1"}
tomb = lambda: {"rb_local_deleted": {"db": "1", "against": "0"}, "rb_local_usn": moved, "updated_at": moved}
counter = table("agentRegistry", rows_changed=[{"key": "localUpdateCount", "columns": {"int_1": moved, "updated_at": moved}}])
share = {"PIONEER/USBANLZ/a/ANLZ0000.DAT": "11"}
after = dict(share)
quick = {"ok": True, "quick_check": ["ok"]}
if kind in ("lock", "my_tags"):
    if kind == "lock":
        step = {"index": 0, "name": "lock-again", "kind": "edit", "id": "10", "about": "the lock again",
                "sets": [{"field": "analysis_lock", "value": "1", "expect": {"status": "edited", "changed": False}}],
                "new_rows": {}, "identical": False}
        o = {"status": "edited", "id": "10", "field": "analysis_lock", "value": "1", "column": "Analysed",
             "changed": False, "before": 1, "after": 1, "stored_before": 233, "stored_after": 233, "local_path": "/x"}
        printed = {"outcomes": [o]}
        details = {"analysis": {"locked": True}}
        columns = {"rb_local_usn": moved, "updated_at": moved}
        diff = diff_of(counter, table("djmdContent", rows_changed=[{"key": "10", "row": {}, "columns": columns}]))
        if mutation == "not-written":
            diff = diff_of()
            diff["identical"] = True
        elif mutation == "other-bit":
            o["stored_after"] = 232
        elif mutation == "bit-clear":
            o.update(stored_before=105, stored_after=105, before=0, after=0)
        elif mutation == "readback":
            details["analysis"]["locked"] = False
        elif mutation == "analysed-column":
            columns["Analysed"] = {"db": "105", "against": "233"}
    else:
        step = {"index": 0, "name": "my-tags-replace", "kind": "my_tags", "id": "10", "about": "a replace",
                "op": "replace", "tags": ["T2"], "sets": [], "new_rows": {}, "identical": False,
                "expect": {"status": "edited", "changed": True, "after": ["T2"]}}
        o = {"status": "edited", "id": "10", "field": "my_tags", "op": "replace", "tags": ["T2"], "changed": True,
             "before": [{"id": "T1", "name": "Peak", "category": "S"}],
             "after": [{"id": "T2", "name": "Warm-up", "category": "S"}], "rows": 2}
        printed = {"id": "10", "outcome": o}
        details = {"my_tags": [{"id": "T2", "name": "Warm-up", "category": "S"}]}
        made = {"ID": "s2", "MyTagID": "T2", "ContentID": "10", "TrackNo": "1", "rb_local_deleted": "0"}
        gone = {"key": "s1", "row": {"ID": "s1", "MyTagID": "T1", "ContentID": "10", "rb_local_deleted": "1"},
                "columns": tomb()}
        rows = table("djmdSongMyTag", rows_added=[made], rows_changed=[gone])
        diff = diff_of(counter, rows)
        if mutation == "other-table":
            diff["tables"].append(table("djmdContent", rows_changed=[{"key": "10", "row": {}, "columns": {"Commnt": moved}}]))
        elif mutation == "catalog":
            diff["tables"].append(table("djmdMyTag", rows_changed=[{"key": "T2", "row": {}, "columns": {"Name": moved}}]))
        elif mutation == "other-track":
            made["ContentID"] = "11"
        elif mutation == "not-tombstoned":
            del gone["columns"]["rb_local_deleted"]
        elif mutation == "removed-row":
            rows["rows_removed"] = [gone["row"]]
        elif mutation == "wrong-tag":
            made["MyTagID"] = "T3"
        elif mutation == "rows":
            o["rows"] = 3
        elif mutation == "readback":
            details["my_tags"] = [{"id": "T1"}]
        elif mutation == "no-counter":
            diff["tables"].remove(counter)
    w("plan.json", {"steps": [step]})
    w("edit-0.json", printed)
    w("edit-0-quick.json", quick)
    w("edit-0-readback.json", {"tracks": [{"id": "10", "details": details}]})
    w("edit-0-diff.json", diff)
    w("edit-0-share-before.json", share)
    w("edit-0-share-after.json", after)
    sys.exit(0)
def node(i, parent, name, kind, path, tracks):
    return {"schema_version": 1, "id": i, "parent_id": parent, "name": name, "kind": kind, "path": path,
            "position": 1, "track_count": len(tracks), "track_ids": tracks}
names = {"folder": "F", "playlist": "Set", "first": "First", "renamed": "Renamed"}
back = [{"id": i, "details": {"title": i}} for i in ("10", "20", "30")]
if kind == "playlist":
    step = {"index": 0, "name": "remove", "kind": "remove", "about": "the first removed",
            "expect": {"status": "edited", "changed": True, "after": ["20", "30"], "not_in_playlist": []}}
    o = {"status": "edited", "op": "remove_tracks", "changed": True, "rows": 3, "not_in_playlist": [],
         "playlist": {"id": "P", "name": "Set", "kind": "playlist", "path": ["F", "Set"]},
         "before": ["10", "20", "30"], "after": ["20", "30"]}
    before = [node("F", None, "F", "folder", ["F"], ["10", "20", "30"]),
              node("P", "F", "Set", "playlist", ["F", "Set"], ["10", "20", "30"])]
    later = [node("F", None, "F", "folder", ["F"], ["20", "30"]),
             node("P", "F", "Set", "playlist", ["F", "Set"], ["20", "30"])]
    renumber = lambda db, against: {"TrackNo": {"db": db, "against": against}, "rb_local_usn": moved, "updated_at": moved}
    e1 = {"key": "e1", "columns": tomb(), "row": {"PlaylistID": "P", "ContentID": "10", "TrackNo": "1"}}
    e2 = {"key": "e2", "columns": renumber("1", "2"), "row": {"PlaylistID": "P", "ContentID": "20", "TrackNo": "1"}}
    e3 = {"key": "e3", "columns": renumber("2", "3"), "row": {"PlaylistID": "P", "ContentID": "30", "TrackNo": "2"}}
    entries = table("djmdSongPlaylist", rows_changed=[e1, e2, e3])
    diff = diff_of(counter, entries)
    if mutation == "other-table":
        diff["tables"].append(table("djmdContent", rows_changed=[{"key": "10", "row": {}, "columns": {"Title": moved}}]))
    elif mutation == "other-playlist":
        entries["rows_changed"].append({"key": "e9", "columns": renumber("1", "2"),
                                        "row": {"PlaylistID": "Q", "ContentID": "40", "TrackNo": "1"}})
    elif mutation == "misnumbered":
        e3["row"]["TrackNo"] = "3"
    elif mutation == "node-changed":
        diff["tables"].append(table("djmdPlaylist", rows_changed=[{"key": "P", "row": {}, "columns": {"Name": moved}}]))
    elif mutation == "rows":
        o["rows"] = 4
    elif mutation == "tree":
        later[1]["track_ids"] = ["30", "20"]
    elif mutation == "removed-row":
        entries["rows_removed"] = [e1["row"]]
    elif mutation == "track-gone":
        back[1] = {"id": "20", "error": "no such track"}
    elif mutation == "share":
        after["PIONEER/USBANLZ/a/ANLZ0000.DAT"] = "12"
else:
    # A folder F holding a playlist P1 and a folder G that holds P2; O beside F.
    step = {"index": 0, "name": "delete-folder", "kind": "delete", "about": "the folder deleted",
            "expect": {"status": "edited", "changed": True}}
    removed = [{"id": "F", "name": "F", "kind": "folder", "path": ["F"], "track_count": 0},
               {"id": "P1", "name": "P1", "kind": "playlist", "path": ["F", "P1"], "track_count": 1},
               {"id": "G", "name": "G", "kind": "folder", "path": ["F", "G"], "track_count": 0},
               {"id": "P2", "name": "P2", "kind": "playlist", "path": ["F", "G", "P2"], "track_count": 1}]
    o = {"status": "edited", "op": "delete", "changed": True, "rows": 6, "removed": removed,
         "playlist": {"id": "F", "name": "F", "kind": "folder", "path": ["F"]}}
    other = node("O", None, "O", "playlist", ["O"], ["10"])
    before = [node("F", None, "F", "folder", ["F"], ["10", "20"]), node("P1", "F", "P1", "playlist", ["F", "P1"], ["10"]),
              node("G", "F", "G", "folder", ["F", "G"], ["20"]), node("P2", "G", "P2", "playlist", ["F", "G", "P2"], ["20"]),
              other]
    later = [other]
    nodes = table("djmdPlaylist", rows_changed=[{"key": n, "row": {"ID": n}, "columns": tomb()} for n in ("F", "P1", "G", "P2")])
    e1 = {"key": "e1", "columns": tomb(), "row": {"PlaylistID": "P1", "ContentID": "10", "TrackNo": "1"}}
    e2 = {"key": "e2", "columns": tomb(), "row": {"PlaylistID": "P2", "ContentID": "20", "TrackNo": "1"}}
    entries = table("djmdSongPlaylist", rows_changed=[e1, e2])
    diff = diff_of(counter, nodes, entries)
    if mutation == "entry-left":
        entries["rows_changed"].remove(e2)
    elif mutation == "node-left":
        removed.pop()
        nodes["rows_changed"].pop()
    elif mutation == "other-entry":
        entries["rows_changed"].append({"key": "e9", "columns": tomb(),
                                        "row": {"PlaylistID": "O", "ContentID": "10", "TrackNo": "1"}})
    elif mutation == "count":
        removed[1]["track_count"] = 2
    elif mutation == "tree":
        later.append(before[3])
w("plan.json", {"ids": ["10", "20", "30"], "unknown_track": "999", "unknown_node": "998", "names": names, "steps": [step]})
w("playlist-0.json", {"op": o["op"], "outcome": o})
w("playlist-0-quick.json", quick)
w("playlist-0-diff.json", diff)
w("playlist-0-tree-before.json", {"playlists": before})
w("playlist-0-tree-after.json", {"playlists": later})
w("playlist-0-readback.json", {"tracks": back})
w("playlist-0-share-before.json", share)
w("playlist-0-share-after.json", after)
PY
}

tc_check_run() { # <check-edit | check-playlist> <dir>
  if [ "$1" = check-edit ]; then
    python3 -I -B "$TCS/lib/tc.py" check-edit "$2/plan.json" 0 "$2" "$2/r.jsonl"
  else
    python3 -I -B "$TCS/lib/tc.py" check-playlist "$2/plan.json" 0 "$2"
  fi
}

# tc_check_mutations <kind> <check> <mutation>:<what it must say>...: the
# step as made passes the check; each mutation fails it with that message.
tc_check_mutations() {
  local kind=$1 check=$2 d="$T/chk/$1" m why out rc case
  shift 2
  tc_checker_more "$kind" "$d/ok"
  out=$(tc_check_run "$check" "$d/ok" 2>&1); rc=$?
  eq "$rc" 0 "$check passes the $kind step as made ($out)"
  for case in "$@"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_more "$kind" "$d/$m" "$m"
    out=$(tc_check_run "$check" "$d/$m" 2>&1); rc=$?
    eq "$rc" 1 "$check catches $kind $m ($out)"
    has "$out" "$why" "and says why ($kind $m)"
  done
}

case_tc_check_edit_catches_what_a_lock_or_my_tag_edit_may_not_change() {
  tc_check_mutations lock check-edit \
    "not-written:rb_local_usn did not move" "other-bit:a bit other than the lock moved" \
    "bit-clear:does not have the lock bit set" "readback:read back analysis_lock=0, the edit says 1" \
    "analysed-column:Analysed changed, but the edits leave it as it was"
  tc_check_mutations my_tags check-edit \
    "other-table:djmdContent changed: a My Tag edit may not change it" \
    "catalog:djmdMyTag changed: a My Tag edit may not change it" \
    "other-track:a new row that is not a live tag of track 10" \
    "not-tombstoned:not a tag of track 10 taken off" \
    "removed-row:rows removed (a tag taken off is tombstoned)" \
    "wrong-tag:rows made for \['T3'\], the tags put on are \['T2'\]" \
    "rows:rows 3, expected 1 made + 1 taken out" \
    "readback:read back my_tags \['T1'\], the edit says \['T2'\]" \
    "no-counter:the update counter did not move"
}

case_tc_check_playlist_catches_what_a_playlist_change_may_not_change() {
  tc_check_mutations playlist check-playlist \
    "other-table:djmdContent changed: a playlist change may not change it" \
    "other-playlist:an entry of playlist Q changed" \
    "misnumbered:track 30 is numbered 3, its place is 2" \
    "node-changed:djmdPlaylist changed: a member edit changes no node" \
    "rows:rows 4, the diff shows 3 entries written" \
    "tree:the tree reads the playlist's tracks as" \
    "removed-row:djmdSongPlaylist: rows removed" \
    "track-gone:track 20 no longer reads back as a track" \
    "share:the share folder changed"
  tc_check_mutations playlist-delete check-playlist \
    "entry-left:1 entries changed, expected the 2 of the removed playlists tombstoned" \
    "node-left:the node and the nodes under it were \['F', 'G', 'P1', 'P2'\]" \
    "other-entry:3 entries changed, expected the 2 of the removed playlists tombstoned" \
    "count:the removed nodes count 3 entries, they held 2" \
    "tree:the tree after holds \['P2'\] of the removed nodes"
}

case_tc_check_edit_catches_what_an_edit_may_not_change() {
  local d="$T/chk" m out rc
  tc_checker_files edit "$d/ok"
  out=$(python3 -I -B "$TCS/lib/tc.py" check-edit "$d/ok/plan.json" 0 "$d/ok" "$d/ok/r.jsonl" 2>&1); rc=$?
  eq "$rc" 0 "the step within what an edit may change passes ($out)"
  local case why
  # <mutation>:<what check-edit must say>
  for case in "other-table:djmdCue changed: an edit may not change it" \
    "other-row:row 11 changed, not the edited track" \
    "unedited-column:Title changed, which the step did not edit" \
    "usn-still:rb_local_usn did not move" "updated-at-still:updated_at did not move" \
    "extra-lookup-row:2 rows made, expected 1" "unnamed-lookup-row:a row no edit names: 78 'H'" \
    "other-counter-row:more than its localUpdateCount row changed" \
    "analysis-files:the analysis files of track 10 changed" "share:the share folder changed"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_files edit "$d/$m" "$m"
    out=$(python3 -I -B "$TCS/lib/tc.py" check-edit "$d/$m/plan.json" 0 "$d/$m" "$d/$m/r.jsonl" 2>&1); rc=$?
    eq "$rc" 1 "check-edit catches $m ($out)"
    has "$out" "$why" "and says why ($m)"
  done
}

case_tc_check_delete_catches_what_a_delete_may_not_change() {
  local d="$T/chk" m out rc
  tc_checker_files delete "$d/ok"
  out=$(python3 -I -B "$TCS/lib/tc.py" check-delete "$d/ok" 0 delete "$d/ok/ids.txt" 2>&1); rc=$?
  eq "$rc" 0 "the delete within what a delete may change passes ($out)"
  local case why
  # <mutation>:<what check-delete must say>
  for case in "history-row:djmdSongHistory changed: a delete may not change it" \
    "other-playlist:an entry of playlist P2, which held no removed track, changed" \
    "other-columns:changed, not a renumbering" "not-tombstoned:e1: .* not tombstoned" \
    "entry-missing:playlist entries not tombstoned" "rows:rows 4, expected 2 tracks + 1 entries" \
    "share:the share folder changed" "renumbered-wrong:e3: TrackNo 4 -> 4, expected 3" \
    "renumbered-twice:e2: TrackNo 3 -> 1, expected 2"; do
    m=${case%%:*} why=${case#*:}
    tc_checker_files delete "$d/$m" "$m"
    out=$(python3 -I -B "$TCS/lib/tc.py" check-delete "$d/$m" 0 delete "$d/$m/ids.txt" 2>&1); rc=$?
    eq "$rc" 1 "check-delete catches $m ($out)"
    has "$out" "$why" "and says why ($m)"
  done
}

case_tc_in_use_file_removed_when_the_run_is_stopped() {
  tc_world
  tc_accepted
  : >"$TC/ctl/kill_in_use"
  tcrun edit.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 143 "edit.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "edit.sh removes the in-use file on the way out"; fi
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
  tcrun new-work.sh --base b1 --label k
  W=$(tail -n1 <<<"$OUT")
  tcrun delete.sh --work "$W" --tool "$TC/tool" 10001
  eq "$RC" 143 "delete.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "delete.sh removes the in-use file on the way out"; fi
  tcrun new-work.sh --base b1 --label q
  W=$(tail -n1 <<<"$OUT")
  tcrun playlist.sh --work "$W" --tool "$TC/tool" 10001 10002
  eq "$RC" 143 "playlist.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "playlist.sh removes the in-use file on the way out"; fi
  tcrun new-work.sh --base b1 --label a
  W=$(tail -n1 <<<"$OUT")
  tc_report
  tcrun artwork.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 143 "artwork.sh stopped by a signal during its in-use case"
  if [ ! -e "$W/library/master.db-journal" ]; then pass; else fail "artwork.sh removes the in-use file on the way out"; fi
  rm "$TC/ctl/kill_in_use"
}

# ---- USB export: usb.sh, take-stick.sh, pack.sh's usb/ ---------------------------

# tc_usb_ready: a working copy whose library the stub changes for usb.sh's
# adds and playlist changes.
tc_usb_ready() {
  tc_work
  echo add >"$TC/ctl/add_mode"
  : >"$TC/ctl/usb_answers"
}

case_tc_usb_refuses_before_any_step() {
  tc_world
  tc_work
  tcrun usb.sh --work "$W"
  eq "$RC" 2 "--tool is needed"
  tcrun usb.sh --work "$W" --tool "$TC/tool" --stick ../x
  eq "$RC" 2 "a stick name is a name"
  tcrun usb.sh --work "$W" --tool "$TC/tool" extra
  eq "$RC" 2 "no other argument"
  tcrun usb.sh --work "$W" --tool "$TC/tool" --stick none
  eq "$RC" 1 "a stick copy that is not there"; has "$OUT" "no stick copy named none" "it says why"
  : >"$W/usb/.left"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a usb/ that is not empty"; has "$OUT" "usb/ is not empty" "it says why"
  rm "$W/usb/.left"
  rmdir "$W/usb"
  ln -s ../.. "$W/usb"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a usb/ that is a link"; has "$OUT" "reached through a symlink" "it says why"
  rm "$W/usb"
  mkdir -m 700 "$W/usb"
  : >"$W/library/master.db-journal"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a library in use"; has "$OUT" "the library is in use" "it says why"
  rm "$W/library/master.db-journal"
  tc_marker_set_here usb_exports 1
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a copy that exported before"; has "$OUT" "already ran the USB acceptance" "it says why"
  tc_marker_set_here usb_exports 0
  tc_marker_set_here state exporting
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a copy left exporting"; has "$OUT" "marked 'exporting'" "it says why"
  tc_marker_set_here state ready
  printf 'x' >>"$W/library/master.db"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "master.db changed outside the scripts"; has "$OUT" "changed outside these scripts" "it says why"
  if [ ! -e "$W/audio/usb" ]; then pass; else fail "no track was made"; fi
  eq "$(grep -c '^usb-' "$TCR/stub-calls.log" || true)" 0 "the tool exported nothing"
}

case_tc_usb_runs_its_steps_with_an_empty_home() {
  tc_world
  tc_usb_ready
  local before
  before=$(marker master_sha256)
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  # The stub refuses every export: each step after the setup is a mismatch,
  # and the run goes on to the end.
  eq "$RC" 1 "the stub's answers are mismatches"
  has "$OUT" "empty-folder: MISMATCH" "the first step runs"
  has "$OUT" "missing-audio: MISMATCH" "every step runs"
  has "$OUT" "found mismatches" "the run fails at the end"
  eq "$(marker state)" ready "each export marks ready again"
  eq "$(marker adds)" 8 "eight tracks added, counted"
  # Five playlists made, four filled, one track taken out.
  eq "$(marker playlists)" 10 "every playlist change counted"
  eq "$(marker usb_exports)" 13 "every export counted"
  if [ "$(marker master_sha256)" != "$before" ]; then pass; else fail "the setup's changes are recorded"; fi
  eq "$(find "$W/audio/usb" -name 'rbx usb *.wav' | wc -l)" 8 "the eight click tracks"
  if [ ! -e "$W/audio/usb-moved" ] && [ -f "$W/audio/usb/rbx usb 7.wav" ]; then pass; else
    fail "the moved file is back"; fi
  if [ ! -e "$W/usb-link" ] && [ ! -L "$W/usb-link" ]; then pass; else fail "the link is removed"; fi
  # Every usb-* call but the listings: HOME an empty folder of the run's
  # own, under the root.
  local envlog
  envlog=$(grep -v '^usb-list ' "$TCR/stub-usb-env.log")
  has "$envlog" "^usb-export " "the exports are among them"
  hasnt "$envlog" "empty=False" "the home folder is empty at every call"
  hasnt "$envlog" "empty=missing" "and there"
  eq "$(grep -cv "home=$TCR/tmp/run\.[^/ ]*/tmp/home config=$TCR/tmp/run\.[^/ ]*/tmp/home/\.config " <<<"$envlog")" 0 \
    "HOME and XDG_CONFIG_HOME are the run's own folder"
  has "$(grep '^usb-export ' "$TCR/stub-calls.log")" "--cancel-after 3\$" "the cancel step"
  has "$(grep '^usb-export ' "$TCR/stub-calls.log")" "--abort-at publishing\$" "the run ended at publishing"
  has "$(grep '^usb-export ' "$TCR/stub-calls.log")" "--abort-at finalizing\$" "and at finalizing"
  has "$(grep '^usb-export ' "$TCR/stub-calls.log")" "--folder $W/library --json" "the copy's own library/"
  has "$(grep '^usb-export ' "$TCR/stub-calls.log")" "--playlist 999999999\$" "a playlist id no node has"
  if [ -f "$W/reports/usb-report.json" ] && [ -f "$W/reports/usb-report.txt" ]; then pass; else
    fail "the report is written"; fi
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a second run is refused"; has "$OUT" "already ran the USB acceptance" "it says why"
}

case_tc_usb_export_that_writes_the_library_or_the_home() {
  tc_world
  tc_usb_ready
  : >"$TC/ctl/export_changes_db"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/export_changes_db"
  eq "$RC" 1 "an export that changes master.db stops the run"
  has "$OUT" "an export changed library/master.db" "it says why"
  eq "$(marker state)" exporting "and leaves exporting"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  eq "$RC" 1 "a copy left exporting is refused"; has "$OUT" "marked 'exporting'" "it says why"
  tcrun new-work.sh --base b1 --label h
  W=$(tail -n1 <<<"$OUT")
  : >"$TC/ctl/home_write"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/home_write"
  eq "$RC" 1 "an export that writes into its home folder stops the run"
  has "$OUT" "wrote into its empty home folder" "it says why"
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder, the home folder with it, is gone"
  # A home folder that cannot be listed is never taken as empty.
  tcrun new-work.sh --base b1 --label u
  W=$(tail -n1 <<<"$OUT")
  : >"$TC/ctl/home_unreadable"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/home_unreadable"
  eq "$RC" 1 "an export that leaves its home folder unreadable stops the run"
  has "$OUT" "cannot list $TCR/tmp/run." "it says why"
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder, the home folder with it, is gone"
  # Stopped by a signal while the link to usb/ is there: it goes however
  # the run ends.
  tcrun new-work.sh --base b1 --label k
  W=$(tail -n1 <<<"$OUT")
  : >"$TC/ctl/kill_on_usb_link"
  tcrun usb.sh --work "$W" --tool "$TC/tool"
  rm "$TC/ctl/kill_on_usb_link"
  eq "$RC" 143 "usb.sh stopped by a signal during the link's refusal"
  if [ ! -e "$W/usb-link" ] && [ ! -L "$W/usb-link" ]; then pass; else fail "usb.sh removes the link on the way out"; fi
  eq "$(marker state)" exporting "the copy is the record: left exporting"
}

# tc_stick: a folder standing in for a stick (an export's layout, hidden
# root and files included); sets STK.
tc_stick() {
  STK="$TC/stick"
  mkdir -p "$STK/.PIONEER/rekordbox" "$STK/Contents/A" "$STK/.Trashes"
  printf 'pdb\n' >"$STK/.PIONEER/rekordbox/export.pdb"
  printf 'audio\n' >"$STK/Contents/A/a.wav"
  printf 'x\n' >"$STK/.hidden"
  touch -d '2020-01-02 03:04:05' "$STK/Contents/A/a.wav"
}

case_tc_take_stick() {
  tc_world
  tc_stick
  tcrun take-stick.sh --from "$STK"
  eq "$RC" 2 "--name is needed"
  tcrun take-stick.sh --from "$TC/nowhere" --name s
  eq "$RC" 2 "a folder that is not there"
  tcrun take-stick.sh --from "$STK/.hidden" --name s
  eq "$RC" 2 "a file is not a folder"
  tcrun take-stick.sh --from "$TC/live" --name s
  eq "$RC" 1 "a protected folder is refused"; has "$OUT" "inside the protected" "it says why"
  tcrun take-stick.sh --from "$TC" --name s
  eq "$RC" 1 "a folder holding the root is refused"; has "$OUT" "would be inside" "it says why"
  TC_ENV=(RBX_TESTCOPY_PROTECTED="$TC/live:$TC/live/share:$TC/music:$STK/Contents")
  tcrun take-stick.sh --from "$STK" --name s
  TC_ENV=()
  eq "$RC" 1 "a folder holding a protected one is refused"
  has "$OUT" "holds the protected $STK/Contents" "it says why"
  mkdir -p "$TC/notastick/Contents"
  tcrun take-stick.sh --from "$TC/notastick" --name s
  eq "$RC" 1 "a folder with no export root is refused"; has "$OUT" "holds no PIONEER or .PIONEER" "it says why"
  mkdir -p "$TC/smalldisk"
  printf '#!/bin/sh\necho "Avail"\necho 10\n' >"$TC/smalldisk/df"
  chmod +x "$TC/smalldisk/df"
  TC_ENV=(PATH="$TC/smalldisk:$PATH")
  tcrun take-stick.sh --from "$STK" --name s
  TC_ENV=()
  eq "$RC" 1 "a folder larger than the free space is refused"; has "$OUT" "is larger than the free space" "it says why"
  if [ ! -e "$TCR/sticks" ]; then pass; else fail "nothing is made"; fi
  local before
  before=$(cd "$STK" && find . -printf '%p %s %T@ %m\n' | sort)
  tcrun take-stick.sh --from "$STK" --name s
  eq "$RC" 0 "a stick's folder is taken ($OUT)"
  local S="$TCR/sticks/s"
  eq "$(tail -n1 <<<"$OUT")" "$S" "it prints the copy's path"
  eq "$(cd "$STK" && find . -printf '%p %s %T@ %m\n' | sort)" "$before" "the folder given is only read"
  for f in .PIONEER/rekordbox/export.pdb Contents/A/a.wav .hidden; do
    if cmp -s "$STK/$f" "$S/folder/$f"; then pass; else fail "$f is copied"; fi
  done
  if [ -d "$S/folder/.Trashes" ]; then pass; else fail "an empty hidden folder is copied"; fi
  eq "$(stat -c %Y "$S/folder/Contents/A/a.wav")" "$(stat -c %Y "$STK/Contents/A/a.wav")" "the times are kept"
  if (cd "$S" && sha256sum --quiet -c SHA256SUMS); then pass; else fail "SHA256SUMS holds"; fi
  eq "$(wc -l <"$S/SHA256SUMS")" 3 "one line per file"
  eq "$(find "$S" -perm /222 | wc -l)" 0 "the copy is read-only"
  eq "$(tc_py_field "$S/stick.json" roots)" '[".PIONEER"]' "stick.json names its root"
  eq "$(tc_py_field "$S/stick.json" source)" "$STK" "and the folder given"
  tcrun take-stick.sh --from "$STK" --name s
  eq "$RC" 1 "a name that exists"; has "$OUT" "copies are never written again" "it says why"
  # A link (or anything but files and folders) is refused before a copy.
  ln -s /nowhere "$STK/Contents/link"
  tcrun take-stick.sh --from "$STK" --name t
  eq "$RC" 1 "a folder holding a link"; has "$OUT" "neither a file nor a folder" "it says why"
  if [ ! -e "$TCR/sticks/t" ]; then pass; else fail "no copy is made"; fi
  rm "$STK/Contents/link"
  eq "$(ls -A "$TCR/tmp")" "" "the run's temp folder is gone"
}

case_tc_usb_on_a_stick_copy() {
  tc_world
  tc_stick
  tcrun take-stick.sh --from "$STK" --name s
  eq "$RC" 0 "a stick's folder is taken ($OUT)"
  tc_usb_ready
  tcrun usb.sh --work "$W" --tool "$TC/tool" --stick s
  eq "$RC" 1 "the stub's refusals are mismatches"
  for f in .PIONEER/rekordbox/export.pdb Contents/A/a.wav .hidden; do
    if cmp -s "$STK/$f" "$W/usb/$f"; then pass; else fail "usb/ starts as the stick copy ($f)"; fi
  done
  eq "$(stat -c %a "$W/usb/Contents/A/a.wav")" 600 "the copy in usb/ is writable"
  eq "$(python3 -I -B "$TCS/lib/tc.py" usb-steps "$W/reports/usb-plan.json" | cut -f2 | tr '\n' ' ')" \
    "empty-folder same-again second-playlist export-track track-taken-out " "steps 1 to 5"
  eq "$(tc_py_field "$W/reports/usb-report.json" stick)" s "the report names the stick"
  # A stick copy that no longer matches its sums is refused.
  tcrun new-work.sh --base b1 --label m
  W=$(tail -n1 <<<"$OUT")
  chmod u+w "$TCR/sticks/s/folder/.hidden"
  printf 'y\n' >"$TCR/sticks/s/folder/.hidden"
  chmod a-w "$TCR/sticks/s/folder/.hidden"
  tcrun usb.sh --work "$W" --tool "$TC/tool" --stick s
  eq "$RC" 1 "a changed stick copy"; has "$OUT" "does not match its SHA256SUMS" "it says why"
  if [ -z "$(ls -A "$W/usb")" ]; then pass; else fail "usb/ is left empty"; fi
}

# tc_packable: an accept report pack.sh takes (no track added).
tc_packable() {
  cat >"$W/reports/accept-report.json" <<JSON
{"ok": true, "work": "$W", "commit": "stub", "tracks": [],
 "key_track": {"tag": "Am", "expect_name": "Am", "new_row": false}}
JSON
}

case_tc_pack_packs_usb() {
  tc_world
  tc_work
  tc_packable
  mkdir -p "$W/usb/PIONEER/rekordbox"
  printf 'pdb\n' >"$W/usb/PIONEER/rekordbox/export.pdb"
  : >"$W/usb/.rbxport-write.lock"
  ln -s /nowhere "$W/usb/link"
  tcrun pack.sh --work "$W"
  eq "$RC" 1 "a usb/ holding a link is refused"; has "$OUT" "neither a file nor a folder" "it says why"
  if [ ! -e "$W/outbox" ]; then pass; else fail "no outbox"; fi
  rm "$W/usb/link"
  # An interrupted export: its journal, a staging folder or a retired
  # journal at the top of usb/.
  local left
  for left in .rbxport-publication .rbxport-staging-x1 .rbxport-retired-x1; do
    mkdir "$W/usb/$left"
    tcrun pack.sh --work "$W"
    rmdir "$W/usb/$left"
    eq "$RC" 1 "a usb/ holding $left is refused"; has "$OUT" "holds an interrupted export" "it says why"
    if [ ! -e "$W/outbox" ]; then pass; else fail "no outbox"; fi
  done
  tcrun pack.sh --work "$W"
  eq "$RC" 0 "packed ($OUT)"
  if cmp -s "$W/usb/PIONEER/rekordbox/export.pdb" "$W/outbox/usb/PIONEER/rekordbox/export.pdb" &&
    [ -f "$W/outbox/usb/.rbxport-write.lock" ]; then pass; else fail "usb/ is packed whole"; fi
  has "$(cat "$W/outbox/SHA256SUMS")" "usb/PIONEER/rekordbox/export.pdb" "and summed"
  has "$(cat "$W/outbox/CHECKLIST.txt")" "a stick set aside for testing" "the checklist says what it is for"
  # An empty usb/ is not packed.
  tcrun new-work.sh --base b1 --label e
  W=$(tail -n1 <<<"$OUT")
  tc_packable
  tcrun pack.sh --work "$W"
  eq "$RC" 0 "packed ($OUT)"
  if [ ! -e "$W/outbox/usb" ]; then pass; else fail "an empty usb/ is not packed"; fi
}
