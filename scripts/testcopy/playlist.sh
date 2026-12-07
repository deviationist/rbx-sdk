#!/usr/bin/env bash
# The playlist acceptance set: change the playlist tree and a playlist's
# tracks in a working copy with the tool's `playlist`, one step at a time,
# and check each step whole.
#   playlist.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] <track id>...
# Once per working copy, which must be marked ready with its recorded
# SHA-256. The track ids (two or more, each a live track of the copy) are
# the tracks the set adds to the playlist it makes. Before each step,
# library/ is copied to snapshots/playlist-<step>/ and the tree is read (the
# tool's `playlist list`); the step's change runs with the working copy
# marked `playlisting` (`ready` again after it, with the new SHA-256; a
# change that writes no row must leave the SHA-256 unchanged); then the
# tool's quick-check (the copy reopened and decrypted), its diff against the
# snapshot (only what the change may change; the share folder must stay
# byte for byte), the tree read again, and the read-back of the tracks,
# which stay in the collection. The first step is the in-use case: an empty
# master.db-journal beside the copy must give not_at_rest and leave the
# SHA-256 unchanged; the script removes the file, however the run ends. The
# set: a folder, a playlist in it and a second one before it, the tracks
# added, added again, reordered, one removed, the playlist renamed, the
# refusals, the folder deleted with all it holds, and deleted again. The
# audio under audio/ must not change. Writes reports/playlist-report.json
# and reports/playlist-report.txt; exit 1 on any mismatch. A working copy of
# a fixture base needs no --passphrase-file. docs/library-edits.md, *Test
# copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: playlist.sh --work <dir> --tool <path> [--passphrase-file <file>] <track id> <track id>..."; }
WORK="" TOOL="" PASS=""
IDS=()
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    -*) usage ;;
    *) IDS+=("$1") ;;
  esac
  shift
done
{ [ -n "$WORK" ] && [ -n "$TOOL" ] && [ "${#IDS[@]}" -ge 2 ]; } || usage
declare -A seen=()
for id in "${IDS[@]}"; do
  [[ $id =~ ^[1-9][0-9]*$ ]] || tc_die 2 "a track id is a number ($id is not)"
  [ -z "${seen[$id]:-}" ] || tc_die 2 "track $id is given twice"
  seen[$id]=1
done
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")

tc_sandbox --work "$WORK" --tool "$TOOL" "${pass_args[@]}" "${IDS[@]}"

# ---- inside the sandbox ------------------------------------------------------

W=$(tc_inside_root "$WORK") || exit
[ "$(dirname -- "$W")" = "$TC_ROOT/work" ] || tc_die 1 "$WORK is not a working copy under $TC_ROOT/work"
M=$(tc_exact "$W/.rbx-work") || exit
LIB=$(tc_exact "$W/library") || exit
DB=$(tc_exact "$LIB/master.db") || exit
R=$(tc_exact "$W/reports") || exit
A=$(tc_exact "$W/audio") || exit
S=$(tc_exact "$W/snapshots") || exit
tc_exact "$LIB/share" >/dev/null || exit
JOURNAL=$(tc_exact "$LIB/master.db-journal") || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work: make one with new-work.sh"
[ "$(tc_marker_get "$M" state)" = ready ] ||
  tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)': a step did not finish; discard it and make a new working copy"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
# A working copy made before the marker counted playlist changes has no
# playlists= line: 0.
playlists_done=$(tc_marker_count "$M" playlists) || exit
if [ "$playlists_done" != 0 ] || [ -e "$R/playlist-ids.txt" ] || compgen -G "$S/playlist-*" >/dev/null; then
  tc_die 1 "$WORK already ran the playlist acceptance; make a new working copy"
fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"
printf '%s\n' "${IDS[@]}" >"$R/playlist-ids.txt"

tool() { tc_tool "$TOOL" "$@"; }

# The id the set takes as unknown: a number that is none of the ids given.
# It is read back with them: each id given must be a track, and it must not.
unknown=999999999
while [ -n "${seen[$unknown]:-}" ]; do unknown=$((unknown - 1)); done
tc_log "the playlist tree, the tracks, and the playlist set"
tool playlist --db "$DB" "${pass_args[@]}" --json list >"$R/playlist-tree.json" || tc_die 1 "playlist list failed"
tool readback --db "$DB" "${pass_args[@]}" --json -- "${IDS[@]}" "$unknown" >"$R/playlist-tracks.json" || true
tc_py playlist-plan "$R/playlist-ids.txt" "$R/playlist-tree.json" "$R/playlist-tracks.json" "$R/playlist-plan.json"

# snapshot <dir>: library/ as it is now (master.db and share/).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$LIB/share" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

mismatch=0
tc_py audio-sums "$A" "$R/playlist-audio-before.json"
tc_py playlist-steps "$R/playlist-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the playlist set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name kind; do
  tc_log "step $i: $name"
  # The step's arguments name the nodes the steps before it made.
  tc_py playlist-args "$R/playlist-plan.json" "$i" "$R" >"$TMPDIR/args" ||
    tc_die 1 "step $name cannot run: a step before it made no node (reports/playlist-report.txt is not written)"
  mapfile -t change <"$TMPDIR/args"
  snap="$S/playlist-$(printf %02d "$i")-$name"
  snapshot "$snap"
  tc_py audio-sums "$LIB/share" "$R/playlist-$i-share-before.json"
  tool playlist --db "$DB" "${pass_args[@]}" --json list >"$R/playlist-$i-tree-before.json" || true
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state playlisting
  if [ "$kind" = in_use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool playlist --db "$DB" "${pass_args[@]}" --json "${change[@]}" >"$R/playlist-$i.json" || rc=$?
  if [ "$kind" = in_use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/playlist-$i.json" outcome.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'playlisting'"
  fi
  after=$(tc_sha "$DB")
  tc_py playlist-status "$R/playlist-$i.json" >"$TMPDIR/status"
  IFS=$'\t' read -r status rows <"$TMPDIR/status"
  if [ "$status" = edited ] && [ "$rows" -gt 0 ]; then
    tc_marker_set "$M" master_sha256 "$after"
    playlists_done=$(tc_marker_count "$M" playlists) || exit
    tc_marker_set "$M" playlists "$((playlists_done + 1))"
  elif [ "$status" = edited ] || [ "$status" = refused ]; then
    [ "$after" = "$before" ] ||
      tc_die 1 "a playlist change that wrote no row changed library/master.db; the working copy stays marked 'playlisting'"
  else
    cat "$R/playlist-$i.json" >&2
    tc_die 1 "step $name failed (exit $rc); the working copy stays marked 'playlisting': discard it"
  fi
  tc_marker_set "$M" state ready
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/playlist-$i-quick.json" || true
  drc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/playlist-$i-diff.json" || drc=$?
  [ "$drc" -le 1 ] || mismatch=1
  tool playlist --db "$DB" "${pass_args[@]}" --json list >"$R/playlist-$i-tree-after.json" || true
  tool readback --db "$DB" "${pass_args[@]}" --json -- "${IDS[@]}" >"$R/playlist-$i-readback.json" || true
  tc_py audio-sums "$LIB/share" "$R/playlist-$i-share-after.json"
  tc_py check-playlist "$R/playlist-plan.json" "$i" "$R" || mismatch=1
done 3<"$TMPDIR/steps"

tc_py audio-sums "$A" "$R/playlist-audio-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py playlist-report "$R/playlist-plan.json" "$R/playlist-results.jsonl" "$R/playlist-audio-before.json" \
  "$R/playlist-audio-after.json" "$R/playlist-report.json" "$R/playlist-report.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the playlist acceptance found mismatches (reports/playlist-report.txt)"
fi
tc_log "playlist acceptance passed: $W"
