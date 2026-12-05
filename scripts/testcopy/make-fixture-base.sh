#!/usr/bin/env bash
# Make an empty fixture library base: no tracks and no personal data, the
# reference point for local end-to-end and integration tests. The tool's
# `fixture` command builds it in a staging folder (this run's temp folder,
# under the root); it is then frozen as <root>/bases/<name>/ the way
# take-base.sh freezes a base (one link per file, SHA256SUMS, read-only),
# and base.json marks it a fixture. The base holds fixture.passphrase:
# new-work.sh copies it into the working copy, where add.sh and
# compare-returned.sh find it without --passphrase-file.
#   make-fixture-base.sh --name <name> --tool <rbx-addtrack>
# Needs RBX_TESTCOPY_PROTECTED (the sandbox); writes only <root>/bases/<name>/
# (read-only once made) and the run's temp folder. Prints the base's path.
# docs/library-edits.md, *Test copies*, *The empty fixture base*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: make-fixture-base.sh --name <name> --tool <path>"; }
NAME="" TOOL=""
while [ $# -gt 0 ]; do
  case $1 in
    --name) tc_value "$1" $#; NAME=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$NAME" ] && [ -n "$TOOL" ]; } || usage
tc_name --name "$NAME"
TOOL=$(tc_tool_path "$TOOL")

tc_sandbox --name "$NAME" --tool "$TOOL"

# ---- inside the sandbox ------------------------------------------------------

BASES=$(tc_exact "$TC_ROOT/bases") || exit
BASE=$(tc_exact "$BASES/$NAME") || exit
[ -d "$BASES" ] || tc_mkdir "$BASES"
[ ! -e "$BASE" ] || tc_die 1 "base $NAME exists at $BASE: bases are never written again"

# The staging folder, under the root; it goes with the run's temp folder.
STAGE=$(mktemp -d "$TMPDIR/fixture.XXXXXX")
STAGE=$(tc_exact "$STAGE") || exit
tc_log "building an empty fixture library in $STAGE"
rc=0
tc_tool "$TOOL" fixture --dir "$STAGE" --json >"$TMPDIR/fixture.out" || rc=$?
if [ "$rc" -ne 0 ]; then
  cat "$TMPDIR/fixture.out" >&2
  tc_die 1 "the tool could not make the fixture library (exit $rc)"
fi
# What the tool makes and nothing else: no -wal, -shm or -journal, no link.
want=$'fixture.json\nfixture.passphrase\nmaster.db\nshare\nshare/PIONEER\nshare/PIONEER/USBANLZ'
got=$(cd "$STAGE" && find . -mindepth 1 -printf '%P\n' | LC_ALL=C sort)
[ "$got" = "$want" ] || tc_die 1 "the fixture folder does not hold exactly the tool's files: $(tr '\n' ' ' <<<"$got")"
odd=$(find "$STAGE" -mindepth 1 ! -type f ! -type d -print -quit)
[ -z "$odd" ] || tc_die 1 "the fixture folder holds a link or a special file ($odd)"

tc_mkdir "$BASE"
for f in master.db fixture.json fixture.passphrase; do
  tc_copy "$STAGE/$f" "$BASE/$f"
  chmod 600 -- "$BASE/$f"
done
for d in share share/PIONEER share/PIONEER/USBANLZ; do
  tc_mkdir "$BASE/$d"
done
sha=$(tc_sha "$BASE/master.db")
[ "$sha" = "$(tc_sha "$STAGE/master.db")" ] || tc_die 1 "the copy's SHA-256 is not the staged master.db's"

tc_log "quick-check of the copy, alone"
rc=0
tc_tool "$TOOL" quick-check --db "$BASE/master.db" --passphrase-file "$BASE/fixture.passphrase" \
  --json >"$TMPDIR/quick.json" || rc=$?
[ "$rc" -eq 0 ] || { cat "$TMPDIR/quick.json" >&2; tc_die 1 "the fixture's master.db fails quick_check alone (exit $rc)"; }
tracks=$(tc_py field "$TMPDIR/quick.json" tracks)
[ "$tracks" = 0 ] || tc_die 1 "the fixture library is not empty ($tracks tracks)"

tc_one_link "$BASE"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
tc_made "$BASE/base.json"
tc_py fixture-base-json "$BASE/base.json" "$NAME" "$BASE/fixture.json" "$TMPDIR/quick.json" "$sha" \
  "$commit" "$(date -u +%FT%TZ)"
tc_seal_base "$BASE" master.db base.json fixture.json fixture.passphrase
TC_DONE=1
tc_log "fixture base $NAME made: 0 tracks, passphrase file $BASE/fixture.passphrase"
printf '%s\n' "$BASE"
