#!/usr/bin/env bash
# Make a fresh working copy of a base.
#   new-work.sh --base <name> [--label <label>]
# Verifies the base, then makes <root>/work/<base>-<UTC stamp>[-<label>]/
# with library/master.db (a copy of the base), library/share/PIONEER/USBANLZ,
# audio/, images/ (the artwork set's images, lib/tc.py gen-images), returned/,
# reports/, usb/ (the folder usb.sh exports to) and the marker .rbx-work
# (ready, no adds, edits, deletes, playlist changes, artwork edits, reloads,
# cue edits or exports yet); from a fixture base (make-fixture-base.sh) also
# fixture.passphrase, marked fixture=1. Prints only the working copy's path.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: new-work.sh --base <name> [--label <label>]"; }
NAME="" LABEL=""
while [ $# -gt 0 ]; do
  case $1 in
    --base) tc_value "$1" $#; NAME=$2; shift ;;
    --label) tc_value "$1" $#; LABEL=$2; shift ;;
    *) usage ;;
  esac
  shift
done
[ -n "$NAME" ] || usage
tc_name --base "$NAME"
[ -z "$LABEL" ] || tc_name --label "$LABEL"

tc_sandbox --base "$NAME" ${LABEL:+--label "$LABEL"}

# ---- inside the sandbox ------------------------------------------------------

BASE=$(tc_exact "$TC_ROOT/bases/$NAME") || exit
[ -d "$BASE" ] || tc_die 1 "no base named $NAME under $TC_ROOT/bases"
if [ ! -f "$BASE/master.db" ] || [ ! -f "$BASE/SHA256SUMS" ]; then tc_die 1 "$BASE is not a base (no master.db or SHA256SUMS)"; fi
(cd "$BASE" && sha256sum --quiet -c SHA256SUMS) >&2 || tc_die 1 "base $NAME does not match its SHA256SUMS"
writable=$(find "$BASE" -perm /222 -print -quit)
[ -z "$writable" ] || tc_die 1 "base $NAME is not read-only ($writable)"
list=$(mktemp "$TMPDIR/files.XXXXXX")
find "$BASE" -type f -print0 >"$list" || tc_die 1 "cannot list every file of base $NAME"
while IFS= read -r -d '' f; do
  [ "$(stat -c %h -- "$f")" -eq 1 ] || tc_die 1 "$f has more than one hard link"
done <"$list"
# A fixture base (base.json, checked above, says so) carries its passphrase
# file, which its SHA256SUMS must cover.
fixture=0
if [ -f "$BASE/base.json" ] && [ "$(tc_py field "$BASE/base.json" fixture)" = true ]; then
  grep -qE '^[0-9a-f]{64}  fixture\.passphrase$' "$BASE/SHA256SUMS" ||
    tc_die 1 "fixture base $NAME has no fixture.passphrase in its SHA256SUMS"
  fixture=1
fi

WORKS="$TC_ROOT/work"
[ -d "$WORKS" ] || tc_mkdir "$WORKS"
WORK="$WORKS/$NAME-$(date -u +%Y%m%dT%H%M%SZ)${LABEL:+-$LABEL}"
tc_mkdir "$WORK"
for d in library library/share library/share/PIONEER library/share/PIONEER/USBANLZ audio returned reports usb; do
  tc_mkdir "$WORK/$d"
done
# The images artwork.sh gives an artwork edit; only ever read after this.
tc_mkdir_tree "$WORK/images"
tc_py gen-images "$WORK/images"
tc_copy "$BASE/master.db" "$WORK/library/master.db"
chmod 600 -- "$WORK/library/master.db"
if [ "$fixture" = 1 ]; then
  tc_copy "$BASE/fixture.passphrase" "$WORK/fixture.passphrase"
  chmod 600 -- "$WORK/fixture.passphrase"
fi
sha=$(tc_sha "$WORK/library/master.db")
tc_made "$WORK/.rbx-work"
printf 'base=%s\nbase_sha256=%s\nfixture=%s\nstate=ready\nmaster_sha256=%s\nadds=0\nedits=0\ndeletes=0\nplaylists=0\nartworks=0\nreloads=0\ncues=0\nusb_exports=0\n' \
  "$NAME" "$(tc_sha "$BASE/master.db")" "$fixture" "$sha" >"$WORK/.rbx-work"
TC_DONE=1
printf '%s\n' "$WORK"
