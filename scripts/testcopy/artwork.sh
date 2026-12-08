#!/usr/bin/env bash
# The artwork acceptance set: set and clear a track's artwork in a working
# copy with the tool's `edit --set artwork=...`, one step at a time, and
# check each step whole.
#   artwork.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] [--base-track <id>]
# Once per working copy, after a passing add.sh; it must be marked ready with
# its recorded SHA-256. The images are the working copy's images/ (made by
# new-work.sh; made here for a working copy made before it), which are only
# read. First the SDK's image check (`artwork-check`) on each image and the
# share check (`share-check`). Before each step, library/ is copied to
# snapshots/artwork-<step>/ and the track is read back; the step's edit runs
# with the working copy marked `artworking` (`ready` again after it, with the
# new SHA-256; a refusal, or a clear of a track without artwork, must leave
# the SHA-256 unchanged); then the tool's quick-check (the copy reopened and
# decrypted), its diff against the snapshot (only the row's ImagePath and
# bookkeeping, the counter and, for a set, the one new folder's three files),
# the read-back of the track (its artwork folder's files, their sizes), and
# the SHA-256 of every file under library/share/ (unchanged but for the new
# folder) and images/ (unchanged). The first step is the in-use case: an
# empty master.db-journal beside the copy must give not_at_rest; the script
# removes the file, however the run ends. The set: the PNG on an added track
# with no artwork, the same image again, UPPER.JPEG on the base track
# (--base-track; a fixture base's first track by default; the key track on a
# copy base without it), a clear of it and the same clear again, the images
# the check refuses, and a link put among share/PIONEER/Artwork's
# three-character folders, to the empty folder trap/: a set refused
# target_unsafe, trap/ still empty, the link removed however the run ends.
# The audio under audio/ must not change. Writes
# reports/artwork-report.json and reports/artwork-report.txt; exit 1 on any
# mismatch. A working copy of a fixture base needs no --passphrase-file.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: artwork.sh --work <dir> --tool <path> [--passphrase-file <file>] [--base-track <id>]"; }
WORK="" TOOL="" PASS="" BASE_TRACK=""
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    --base-track) tc_value "$1" $#; BASE_TRACK=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$WORK" ] && [ -n "$TOOL" ]; } || usage
[ -z "$BASE_TRACK" ] || [[ $BASE_TRACK =~ ^[1-9][0-9]*$ ]] || tc_die 2 "--base-track is a track id, a number ($BASE_TRACK is not)"
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")

tc_sandbox --work "$WORK" --tool "$TOOL" "${pass_args[@]}" ${BASE_TRACK:+--base-track "$BASE_TRACK"}

# ---- inside the sandbox ------------------------------------------------------

W=$(tc_inside_root "$WORK") || exit
[ "$(dirname -- "$W")" = "$TC_ROOT/work" ] || tc_die 1 "$WORK is not a working copy under $TC_ROOT/work"
M=$(tc_exact "$W/.rbx-work") || exit
LIB=$(tc_exact "$W/library") || exit
DB=$(tc_exact "$LIB/master.db") || exit
R=$(tc_exact "$W/reports") || exit
A=$(tc_exact "$W/audio") || exit
I=$(tc_exact "$W/images") || exit
S=$(tc_exact "$W/snapshots") || exit
TRAP=$(tc_exact "$W/trap") || exit
SHARE=$(tc_exact "$LIB/share") || exit
JOURNAL=$(tc_exact "$LIB/master.db-journal") || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work: make one with new-work.sh"
[ "$(tc_marker_get "$M" state)" = ready ] ||
  tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)': a step did not finish; discard it and make a new working copy"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
[ -f "$R/accept-report.json" ] || tc_die 1 "$WORK has no reports/accept-report.json: run add.sh first"
[ "$(tc_py field "$R/accept-report.json" ok)" = true ] ||
  tc_die 1 "the add acceptance of $WORK did not pass: artwork.sh runs after a passing add.sh"
# A working copy made before the marker counted artwork edits has no
# artworks= line: 0.
artworks_done=$(tc_marker_count "$M" artworks) || exit
if [ "$artworks_done" != 0 ] || [ -e "$R/artwork-plan.json" ] || compgen -G "$S/artwork-*" >/dev/null ||
  [ -e "$TRAP" ] || [ -L "$TRAP" ]; then
  tc_die 1 "$WORK already ran the artwork acceptance; make a new working copy"
fi
if [ ! -d "$SHARE" ] || [ -L "$SHARE" ]; then tc_die 1 "library/share is not a plain folder"; fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
base_json=-
if [ "$(tc_marker_get "$M" fixture)" = 1 ]; then
  base_json=$(tc_exact "$TC_ROOT/bases/$(tc_marker_get "$M" base)/base.json") || exit
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"
# The images: made by new-work.sh; a working copy made before it gets them
# here. Either way each is checked to be what the set expects (nothing is
# written when they are).
if [ ! -e "$I" ] && [ ! -L "$I" ]; then tc_mkdir "$I"; fi
if [ ! -d "$I" ] || [ -L "$I" ]; then tc_die 1 "images/ is not a plain folder"; fi
tc_py gen-images "$I"
tc_mkdir "$TRAP"

tool() { tc_tool "$TOOL" "$@"; }

tc_log "the tracks, the image checks, the share check, and the artwork set"
# The two tracks the set edits, read back before the plan is made: each must
# be a track, and the added one must show no artwork.
mapfile -t tracks < <(tc_py artwork-tracks "$R/accept-report.json" "$base_json" "${BASE_TRACK:--}")
[ "${#tracks[@]}" = 2 ] || tc_die 1 "cannot tell which tracks the artwork set edits"
tool readback --db "$DB" "${pass_args[@]}" --json -- "${tracks[@]}" >"$R/artwork-tracks.json" || true
tc_py artwork-plan "$R/accept-report.json" "$base_json" "${BASE_TRACK:--}" "$I" "$R/artwork-tracks.json" "$R/artwork-plan.json"
tc_py tree-sums "$I" "$R/artwork-images-before.json"
tc_py audio-sums "$A" "$R/artwork-audio-before.json"

mismatch=0
tc_py artwork-check-paths "$R/artwork-plan.json" >"$TMPDIR/checks"
while IFS=$'\t' read -r -u 3 i image; do
  tool artwork-check --image "$image" --json >"$R/artwork-check-$i.json" || true
done 3<"$TMPDIR/checks"
tc_py check-images "$R/artwork-plan.json" "$R" || mismatch=1
tool share-check --db "$DB" --json >"$R/artwork-share-check.json" || true
[ "$(tc_py field "$R/artwork-share-check.json" ok)" = true ] || {
  cat "$R/artwork-share-check.json" >&2
  tc_die 1 "the working copy's share folder is not one an artwork set writes into"
}

# snapshot <dir>: library/ as it is now (master.db and share/; a link in the
# share is copied as a link).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$SHARE" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

tc_py artwork-steps "$R/artwork-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the artwork set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name kind id; do
  tc_log "step $i: $name (track $id)"
  link=""
  if [ "$kind" = trap ]; then
    # A link among the three-character folders upstream picks from, to an
    # empty folder of the working copy; removed however the run ends.
    art=$(tc_exact "$SHARE/PIONEER/Artwork") || exit
    # The sets before make the artwork folder; a stub tool makes none.
    [ -e "$SHARE/PIONEER" ] || tc_mkdir "$SHARE/PIONEER"
    [ -e "$art" ] || tc_mkdir "$art"
    link=$(tc_exact "$art/$(tc_py trap-name "$art")") || exit
    [ ! -e "$link" ] && [ ! -L "$link" ] || tc_die 1 "$link exists"
    tc_drop_on_exit "$link"
    ln -s -- "$TRAP" "$link"
    tool share-check --db "$DB" --json >"$R/artwork-$i-share-check.json" || true
    [ "$(tc_py field "$R/artwork-$i-share-check.json" reason)" = target_unsafe ] || {
      tc_log "the share check did not find the link (reports/artwork-$i-share-check.json)"
      mismatch=1
    }
  fi
  snap="$S/artwork-$(printf %02d "$i")-$name"
  snapshot "$snap"
  tc_py tree-sums "$SHARE" "$R/artwork-$i-share-before.json"
  tc_py tree-sums "$I" "$R/artwork-$i-images-before.json"
  tool readback --db "$DB" "${pass_args[@]}" --json -- "$id" >"$R/artwork-$i-readback-before.json" || true
  call=(edit --db "$DB" --id "$id")
  while IFS= read -r one; do call+=(--set "$one"); done < <(tc_py artwork-args "$R/artwork-plan.json" "$i")
  call+=("${pass_args[@]}" --json)
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state artworking
  if [ "$kind" = in_use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool "${call[@]}" >"$R/artwork-$i.json" || rc=$?
  if [ "$kind" = in_use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/artwork-$i.json" outcomes.0.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'artworking'"
  fi
  after=$(tc_sha "$DB")
  IFS=$'\t' read -r status changed < <(tc_py artwork-status "$R/artwork-$i.json")
  if [ "$rc" = 0 ] && [ "$status" = edited ] && [ "$changed" = 1 ]; then
    tc_marker_set "$M" master_sha256 "$after"
    artworks_done=$(tc_marker_count "$M" artworks) || exit
    tc_marker_set "$M" artworks "$((artworks_done + 1))"
  elif { [ "$rc" = 0 ] && [ "$status" = edited ]; } || { [ "$rc" = 1 ] && [ "$status" = refused ]; }; then
    [ "$after" = "$before" ] ||
      tc_die 1 "an artwork edit that wrote nothing changed library/master.db; the working copy stays marked 'artworking'"
  else
    cat "$R/artwork-$i.json" >&2
    tc_die 1 "step $name failed (exit $rc); the working copy stays marked 'artworking': discard it"
  fi
  tc_marker_set "$M" state ready
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/artwork-$i-quick.json" || true
  drc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/artwork-$i-diff.json" || drc=$?
  [ "$drc" -le 1 ] || mismatch=1
  tool readback --db "$DB" "${pass_args[@]}" --json -- "$id" >"$R/artwork-$i-readback-after.json" || true
  tc_py tree-sums "$SHARE" "$R/artwork-$i-share-after.json"
  tc_py tree-sums "$I" "$R/artwork-$i-images-after.json"
  if [ -n "$link" ]; then
    tc_py trap-listing "$TRAP" "$R/artwork-$i-trap.json"
    rm -f -- "$link"
    tc_keep_on_exit
  fi
  tc_py check-artwork "$R/artwork-plan.json" "$i" "$R" || mismatch=1
done 3<"$TMPDIR/steps"

tc_py audio-sums "$A" "$R/artwork-audio-after.json"
tc_py tree-sums "$I" "$R/artwork-images-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py artwork-report "$R/artwork-plan.json" "$R/artwork-results.jsonl" "$R/artwork-audio-before.json" \
  "$R/artwork-audio-after.json" "$R/artwork-images-before.json" "$R/artwork-images-after.json" \
  "$R/artwork-report.json" "$R/artwork-report.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the artwork acceptance found mismatches (reports/artwork-report.txt)"
fi
tc_log "artwork acceptance passed: $W"
