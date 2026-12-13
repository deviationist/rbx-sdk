#!/usr/bin/env bash
# The USB export acceptance set: export a working copy's playlists and
# tracks to its usb/ folder with the tool's `usb-export`, one step at a
# time, and check each step whole.
#   usb.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] [--stick <name>]
# Once per working copy, which must be marked ready with its recorded
# SHA-256, and whose usb/ must be empty. An export reads each track's audio
# from its stored path, so the script makes its own tracks: lib/tc.py writes
# eight short click tracks into audio/usb/, and the tool's `add` adds each
# with no path map (marked `adding`, then `ready`), so its stored path is its
# local path; then its `playlist` makes a folder with two playlists in it and
# two playlists at the top, and fills them (marked `playlisting`). Each step
# lists usb/ before and after (the tool's `usb-list`), and the copy's
# master.db SHA-256 must be the recorded one after every step: an export only
# reads the library. Each export runs with the working copy marked
# `exporting` (`ready` again after it, `usb_exports` counting it), and every
# `usb-*` call with HOME and XDG_CONFIG_HOME an empty folder of the run's own
# (the export copies the DJ's settings from the rekordbox settings folder
# under them). The steps: an empty folder (usb-show, the dry run, an export
# of the first playlist, usb-verify); the same again (up to date, nothing
# written); a second playlist (the first re-exported); Export Track (a track
# in no playlist); a track taken out of the first playlist in the copy (the
# tool's `playlist remove`), then an export (its audio removed); a cancel
# after a few progress events (the folder as before); an export ended at
# `publishing` (its stage left) and one ended at `finalizing` (its journal
# left: usb-show says recovery_pending, the dry run would_recover_first),
# then the next export (recovered, read back); refusals that change nothing
# (a folder that is a link, the copy's own library/, a playlist id not in
# the library); a track whose file is moved away, then an export (skipped
# and listed, the rest exported; the file is moved back). With --stick
# <name>, usb/ starts as a copy of <root>/sticks/<name>/folder/ (take-stick.sh)
# and steps 1 to 5 run on it. The audio under audio/ and the files under
# library/share/ must not change during the steps. Writes
# reports/usb-report.json and reports/usb-report.txt; exit 1 on any
# mismatch. A working copy of a fixture base needs no --passphrase-file.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: usb.sh --work <dir> --tool <path> [--passphrase-file <file>] [--stick <name>]"; }
WORK="" TOOL="" PASS="" STICK=""
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    --stick) tc_value "$1" $#; STICK=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$WORK" ] && [ -n "$TOOL" ]; } || usage
[ -z "$STICK" ] || tc_name --stick "$STICK"
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")

tc_sandbox --work "$WORK" --tool "$TOOL" "${pass_args[@]}" ${STICK:+--stick "$STICK"}

# ---- inside the sandbox ------------------------------------------------------

W=$(tc_inside_root "$WORK") || exit
[ "$(dirname -- "$W")" = "$TC_ROOT/work" ] || tc_die 1 "$WORK is not a working copy under $TC_ROOT/work"
M=$(tc_exact "$W/.rbx-work") || exit
LIB=$(tc_exact "$W/library") || exit
DB=$(tc_exact "$LIB/master.db") || exit
R=$(tc_exact "$W/reports") || exit
A=$(tc_exact "$W/audio") || exit
AU=$(tc_exact "$A/usb") || exit
MOVED=$(tc_exact "$A/usb-moved") || exit
U=$(tc_exact "$W/usb") || exit
LINK=$(tc_exact "$W/usb-link") || exit
SHARE=$(tc_exact "$LIB/share") || exit
JOURNAL=$(tc_exact "$LIB/master.db-journal") || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work: make one with new-work.sh"
[ "$(tc_marker_get "$M" state)" = ready ] ||
  tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)': a step did not finish; discard it and make a new working copy"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
# A working copy made before the marker counted exports has no usb_exports=
# line: 0.
exports_done=$(tc_marker_count "$M" usb_exports) || exit
if [ "$exports_done" != 0 ] || [ -e "$R/usb-manifest.json" ] || [ -e "$R/usb-plan.json" ] ||
  [ -e "$AU" ] || [ -L "$AU" ] || [ -e "$MOVED" ] || [ -L "$MOVED" ]; then
  tc_die 1 "$WORK already ran the USB acceptance; make a new working copy"
fi
if [ -e "$LINK" ] || [ -L "$LINK" ]; then tc_die 1 "$LINK exists: the refusal step makes it"; fi
if [ ! -d "$SHARE" ] || [ -L "$SHARE" ]; then tc_die 1 "library/share is not a plain folder"; fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ -e "$U" ] || [ -L "$U" ]; then
  [ -d "$U" ] || tc_die 1 "usb/ is not a folder"
  [ -z "$(ls -A -- "$U")" ] || tc_die 1 "usb/ is not empty: the set starts from an empty folder (or a stick's copy, with --stick)"
fi
SF=""
if [ -n "$STICK" ]; then
  SK=$(tc_exact "$TC_ROOT/sticks/$STICK") || exit
  [ -d "$SK" ] || tc_die 1 "no stick copy named $STICK under $TC_ROOT/sticks (take one with take-stick.sh)"
  SF=$(tc_exact "$SK/folder") || exit
  { [ -d "$SF" ] && [ -f "$SK/stick.json" ] && [ -f "$SK/SHA256SUMS" ]; } ||
    tc_die 1 "$SK is not a stick copy (no folder/, stick.json or SHA256SUMS)"
  (cd "$SK" && sha256sum --quiet -c SHA256SUMS) >&2 || tc_die 1 "stick copy $STICK does not match its SHA256SUMS"
  writable=$(find "$SK" -perm /222 -print -quit)
  [ -z "$writable" ] || tc_die 1 "stick copy $STICK is not read-only ($writable)"
fi
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$U" ] || tc_mkdir "$U"

tool() { tc_tool "$TOOL" "$@"; }
# The usb-* commands: HOME and XDG_CONFIG_HOME an empty folder.
utool() { tc_tool_home "$TOOL" "$@"; }
# listing <folder> <out>: every entry under the folder (usb-list).
listing() { tool usb-list --folder "$1" --json >"$2" || tc_die 1 "usb-list of $1 failed"; }

# lib_change <out> <state> <count> <tool args...>: one change to the library
# with the tool, the copy marked <state> while it runs, then ready with the
# new SHA-256 and <count> one up. It must change master.db.
lib_change() {
  local out=$1 state=$2 count=$3 before after rc=0
  shift 3
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state "$state"
  tool "$@" >"$out" || rc=$?
  [ "$rc" = 0 ] || {
    cat "$out" >&2
    tc_die 1 "the tool's $1 did not make its change (exit $rc); the working copy stays marked '$state'"
  }
  after=$(tc_sha "$DB")
  [ "$after" != "$before" ] || tc_die 1 "the tool's $1 wrote nothing; the working copy stays marked '$state'"
  tc_marker_set "$M" master_sha256 "$after"
  tc_marker_set "$M" "$count" "$(($(tc_marker_count "$M" "$count") + 1))"
  tc_marker_set "$M" state ready
}

# usb_export <out> <folder> <usb-export args...>: one export, the copy marked
# exporting while it runs; master.db must not change. What it did is its
# JSON (its outcome, or `aborted_at`), which the step's check reads.
usb_export() {
  local out=$1 folder=$2 before
  shift 2
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state exporting
  utool usb-export --db "$DB" "${pass_args[@]}" --folder "$folder" --json "$@" >"$out" || :
  [ "$(tc_sha "$DB")" = "$before" ] ||
    tc_die 1 "an export changed library/master.db; the working copy stays marked 'exporting'"
  tc_marker_set "$M" usb_exports "$(($(tc_marker_count "$M" usb_exports) + 1))"
  tc_marker_set "$M" state ready
}

if [ -n "$STICK" ]; then
  tc_log "usb/ from the stick copy $STICK"
  tc_cp -R --preserve=timestamps -- "$SF/." "$U/" || tc_die 1 "cannot copy the stick copy into usb/"
  chmod -R u+w -- "$U"
  tc_py stick-listing "$U" "$R/usb-stick-copy.json" || tc_die 1 "cannot list usb/"
  tc_py same-stick "$SK/stick.json" "$R/usb-stick-copy.json" || tc_die 1 "usb/ is not the stick copy as taken"
fi

tc_log "usb.sh's tracks, added with no path map, and its playlists"
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/usb-keys-before.json" || tc_die 1 "keys failed"
tc_mkdir "$AU"
tc_py usb-gen "$AU" "$R/usb-manifest.json"
tc_py usb-files "$R/usb-manifest.json" >"$TMPDIR/usb-files"
declare -A TID=() PID=()
: >"$R/usb-ids.tsv"
while IFS=$'\t' read -r -u 3 name file; do
  lib_change "$R/usb-add-$name.json" adding adds add --db "$DB" "${pass_args[@]}" --json -- "$file"
  [ "$(tc_py field "$R/usb-add-$name.json" outcomes.0.status)" = added ] || tc_die 1 "$file was not added"
  TID[$name]=$(tc_py field "$R/usb-add-$name.json" outcomes.0.id)
  printf 'track\t%s\t%s\n' "$name" "${TID[$name]}" >>"$R/usb-ids.tsv"
done 3<"$TMPDIR/usb-files"
tc_py usb-playlists >"$TMPDIR/usb-playlists"
while IFS=$'\t' read -r -u 3 key name parent members; do
  args=(create --name "$name")
  [ "$key" != folder ] || args+=(--folder)
  [ "$parent" = - ] || args+=(--parent "${PID[$parent]}")
  lib_change "$R/usb-playlist-$key.json" playlisting playlists playlist --db "$DB" "${pass_args[@]}" --json "${args[@]}"
  PID[$key]=$(tc_py field "$R/usb-playlist-$key.json" outcome.playlist.id)
  [ -n "${PID[$key]}" ] || tc_die 1 "the playlist $name was not made"
  printf 'playlist\t%s\t%s\n' "$key" "${PID[$key]}" >>"$R/usb-ids.tsv"
  if [ -n "$members" ]; then
    ids=()
    for t in $members; do ids+=("${TID[$t]}"); done
    lib_change "$R/usb-playlist-$key-add.json" playlisting playlists \
      playlist --db "$DB" "${pass_args[@]}" --json add --id "${PID[$key]}" -- "${ids[@]}"
  fi
done 3<"$TMPDIR/usb-playlists"
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/usb-keys-after.json" || tc_die 1 "keys failed"
tool playlist --db "$DB" "${pass_args[@]}" --json list >"$R/usb-tree.json" || tc_die 1 "playlist list failed"
tc_py usb-plan "$R/usb-manifest.json" "$R/usb-ids.tsv" "$R/usb-tree.json" "${STICK:--}" "$R/usb-plan.json"
UNKNOWN=$(tc_py usb-value "$R/usb-plan.json" unknown_playlist)
tc_py audio-sums "$A" "$R/usb-audio-before.json"
tc_py audio-sums "$SHARE" "$R/usb-share-before.json"

mismatch=0
tc_py usb-steps "$R/usb-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the USB set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name; do
  tc_log "step $i: $name"
  P="$R/usb-$i"
  listing "$U" "$P-before.json"
  case $name in
    empty-folder)
      utool usb-show --folder "$U" --db "$DB" "${pass_args[@]}" --json >"$P-show.json" || true
      utool usb-preview --db "$DB" "${pass_args[@]}" --folder "$U" --playlist "${PID[first]}" --json \
        >"$P-preview.json" || true
      usb_export "$P-export.json" "$U" --playlist "${PID[first]}"
      utool usb-verify --folder "$U" --json >"$P-verify.json" || true
      utool usb-show --folder "$U" --db "$DB" "${pass_args[@]}" --json >"$P-show-after.json" || true
      ;;
    same-again)
      usb_export "$P-export.json" "$U" --playlist "${PID[first]}"
      ;;
    second-playlist)
      utool usb-preview --db "$DB" "${pass_args[@]}" --folder "$U" --playlist "${PID[second]}" --json \
        >"$P-preview.json" || true
      usb_export "$P-export.json" "$U" --playlist "${PID[second]}"
      utool usb-show --folder "$U" --db "$DB" "${pass_args[@]}" --json >"$P-show-after.json" || true
      ;;
    export-track)
      usb_export "$P-export.json" "$U" --track "${TID[t5]}"
      utool usb-show --folder "$U" --db "$DB" "${pass_args[@]}" --json >"$P-show-after.json" || true
      ;;
    track-taken-out)
      lib_change "$P-remove.json" playlisting playlists \
        playlist --db "$DB" "${pass_args[@]}" --json remove --id "${PID[first]}" -- "${TID[t3]}"
      usb_export "$P-export.json" "$U" --playlist "${PID[first]}"
      ;;
    cancel)
      usb_export "$P-export.json" "$U" --playlist "${PID[third]}" --cancel-after 3
      ;;
    interrupted)
      usb_export "$P-export-a.json" "$U" --playlist "${PID[third]}" --abort-at publishing
      listing "$U" "$P-after-a.json"
      utool usb-show --folder "$U" --json >"$P-show-a.json" || true
      usb_export "$P-export-b.json" "$U" --playlist "${PID[third]}" --abort-at finalizing
      utool usb-show --folder "$U" --json >"$P-show-b.json" || true
      utool usb-preview --db "$DB" "${pass_args[@]}" --folder "$U" --playlist "${PID[third]}" --json \
        >"$P-preview-b.json" || true
      usb_export "$P-export-c.json" "$U" --playlist "${PID[third]}"
      utool usb-verify --folder "$U" --json >"$P-verify-c.json" || true
      ;;
    refusals)
      # A link to usb/, beside it; removed however the run ends.
      tc_drop_on_exit "$LINK"
      ln -s usb "$LINK"
      usb_export "$P-export-link.json" "$LINK" --playlist "${PID[first]}"
      rm -f -- "$LINK"
      tc_keep_on_exit
      listing "$LIB" "$P-library-before.json"
      usb_export "$P-export-library.json" "$LIB" --playlist "${PID[first]}"
      listing "$LIB" "$P-library-after.json"
      usb_export "$P-export-unknown.json" "$U" --playlist "$UNKNOWN"
      ;;
    missing-audio)
      gone=$(tc_py usb-value "$R/usb-plan.json" tracks.t7.file)
      tc_mkdir "$MOVED"
      mv -- "$gone" "$MOVED/"
      utool usb-preview --db "$DB" "${pass_args[@]}" --folder "$U" --playlist "${PID[fourth]}" --json \
        >"$P-preview.json" || true
      usb_export "$P-export.json" "$U" --playlist "${PID[fourth]}"
      utool usb-verify --folder "$U" --json >"$P-verify.json" || true
      mv -- "$MOVED/$(basename -- "$gone")" "$gone"
      rmdir -- "$MOVED"
      ;;
    *) tc_die 1 "no step named $name" ;;
  esac
  listing "$U" "$P-after.json"
  [ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
    tc_die 1 "library/master.db changed during step $name"
  tc_py check-usb "$R/usb-plan.json" "$i" "$R" || mismatch=1
done 3<"$TMPDIR/steps"

tc_py audio-sums "$A" "$R/usb-audio-after.json"
tc_py audio-sums "$SHARE" "$R/usb-share-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py usb-report "$R/usb-plan.json" "$R/usb-results.jsonl" "$R/usb-audio-before.json" "$R/usb-audio-after.json" \
  "$R/usb-share-before.json" "$R/usb-share-after.json" "$R/usb-keys-before.json" "$R/usb-keys-after.json" \
  "$R/usb-report.json" "$R/usb-report.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the USB acceptance found mismatches (reports/usb-report.txt)"
fi
tc_log "USB acceptance passed: $W"
