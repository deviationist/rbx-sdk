#!/usr/bin/env bash
# The cue acceptance set: edit a track's cues in a working copy with the
# tool's `cue`, one step at a time, and check each step whole.
#   cues.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] [<track id>]
# Once per working copy, which must be marked ready with its recorded
# SHA-256. The track is the one given, or the analysed WAV add.sh added (as
# edit.sh picks it); it must be a live track, with five free hot cue pads
# and room in its MEMORY list. First the tool's `cue-survey` reads every
# track's cues and its rows as stored (reports/cue-survey-before.json: on a
# copy of a real library, the rows rekordbox wrote, where they read
# otherwise than stored, and the tracks whose live hot cues share a pad;
# reported, not checked) and gives a cue id no row has. Before each step,
# library/ is copied to snapshots/cue-<step>/ and the track's cues are read
# (the tool's `cues`); the step's change runs with the working copy marked
# `cueing` (`ready` again after it, with the new SHA-256 when the outcome
# wrote a row; a refusal, a match or a change that writes no row must leave
# the SHA-256 unchanged); then the tool's quick-check, its diff against the
# snapshot (only the track's djmdCue rows the change writes, in the columns
# it may write, and the counter; the share folder byte for byte), the cues
# read again, which must be the cues before as the change leaves them, and
# the read-back of the track, and the cue the outcome names read on its own
# (the tool's `cues --cue`). The first step is the in-use case: an empty
# master.db-journal beside the copy must give not_at_rest and leave the
# SHA-256 unchanged; the script removes the file, however the run ends. The
# set: hot cues, a taken pad, a memory cue and two memory loops (each also
# matched 15 ms later), the MEMORY list to its ten and an eleventh refused,
# a hot loop, pad moves, colors and comments, the Active Loop on the set's
# loops, deletes and the refusals. After the set, the survey again (reports/cue-survey-after.json):
# the track must read as its rows say. The audio under audio/ must not
# change. Writes reports/cue-report.json and reports/cue-report.txt; exit 1
# on any mismatch. A working copy of a fixture base needs no
# --passphrase-file. docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: cues.sh --work <dir> --tool <path> [--passphrase-file <file>] [<track id>]"; }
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
{ [ -n "$WORK" ] && [ -n "$TOOL" ] && [ "${#IDS[@]}" -le 1 ]; } || usage
for id in "${IDS[@]}"; do
  [[ $id =~ ^[1-9][0-9]*$ ]] || tc_die 2 "a track id is a number ($id is not)"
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
# A working copy made before the marker counted cue edits has no cues=
# line: 0.
cues_done=$(tc_marker_count "$M" cues) || exit
if [ "$cues_done" != 0 ] || [ -e "$R/cue-ids.txt" ] || compgen -G "$S/cue-*" >/dev/null; then
  tc_die 1 "$WORK already ran the cue acceptance; make a new working copy"
fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
if [ "${#IDS[@]}" -eq 0 ]; then
  picked=$(tc_py cue-track "$R/accept-report.json") || exit
  IDS=("$picked")
fi
TRACK=${IDS[0]}
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"
printf '%s\n' "$TRACK" >"$R/cue-ids.txt"

tool() { tc_tool "$TOOL" "$@"; }

tc_log "the cue survey, the track ($TRACK), and the cue set"
tool cue-survey --db "$DB" "${pass_args[@]}" --json >"$R/cue-survey-before.json" || tc_die 1 "cue-survey failed"
tool readback --db "$DB" "${pass_args[@]}" --json -- "$TRACK" >"$R/cue-track.json" || true
tc_py cue-plan "$R/cue-ids.txt" "$R/cue-track.json" "$R/cue-survey-before.json" "$R/cue-plan.json"

# snapshot <dir>: library/ as it is now (master.db and share/).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$LIB/share" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

mismatch=0
tc_py audio-sums "$A" "$R/cue-audio-before.json"
tc_py cue-steps "$R/cue-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the cue set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name; do
  tc_log "step $i: $name"
  # The step's arguments name the cues the steps before it made; each ends in
  # a NUL, as a comment may hold a line break.
  tc_py cue-args "$R/cue-plan.json" "$i" "$R" >"$TMPDIR/args" ||
    tc_die 1 "step $name cannot run: a step before it made no cue (reports/cue-report.txt is not written)"
  mapfile -d '' -t change <"$TMPDIR/args"
  snap="$S/cue-$(printf %02d "$i")-$name"
  snapshot "$snap"
  tc_py audio-sums "$LIB/share" "$R/cue-$i-share-before.json"
  tool cues --db "$DB" "${pass_args[@]}" --id "$TRACK" --json >"$R/cue-$i-cues-before.json" || true
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state cueing
  if [ "$name" = in-use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool cue --db "$DB" "${pass_args[@]}" --json "${change[@]}" >"$R/cue-$i.json" || rc=$?
  if [ "$name" = in-use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/cue-$i.json" outcome.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'cueing'"
  fi
  after=$(tc_sha "$DB")
  tc_py cue-status "$R/cue-$i.json" >"$TMPDIR/status"
  IFS=$'\t' read -r status rows named <"$TMPDIR/status"
  if [ "$status" = edited ] && [ "$rows" -gt 0 ]; then
    tc_marker_set "$M" master_sha256 "$after"
    cues_done=$(tc_marker_count "$M" cues) || exit
    tc_marker_set "$M" cues "$((cues_done + 1))"
  elif [ "$status" = edited ] || [ "$status" = refused ]; then
    [ "$after" = "$before" ] ||
      tc_die 1 "a cue change that wrote no row changed library/master.db; the working copy stays marked 'cueing'"
  else
    cat "$R/cue-$i.json" >&2
    tc_die 1 "step $name failed (exit $rc); the working copy stays marked 'cueing': discard it"
  fi
  tc_marker_set "$M" state ready
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/cue-$i-quick.json" || true
  drc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/cue-$i-diff.json" || drc=$?
  [ "$drc" -le 1 ] || mismatch=1
  tool cues --db "$DB" "${pass_args[@]}" --id "$TRACK" --json >"$R/cue-$i-cues-after.json" || true
  tool readback --db "$DB" "${pass_args[@]}" --json -- "$TRACK" >"$R/cue-$i-readback.json" || true
  # The cue the outcome names, read on its own.
  if [ "$named" != - ]; then
    tool cues --db "$DB" "${pass_args[@]}" --cue "$named" --json >"$R/cue-$i-cue.json" || true
  fi
  tc_py audio-sums "$LIB/share" "$R/cue-$i-share-after.json"
  tc_py check-cue "$R/cue-plan.json" "$i" "$R" || mismatch=1
done 3<"$TMPDIR/steps"

tool cue-survey --db "$DB" "${pass_args[@]}" --json >"$R/cue-survey-after.json" || tc_die 1 "cue-survey failed"
tc_py audio-sums "$A" "$R/cue-audio-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py cue-report "$R/cue-plan.json" "$R/cue-results.jsonl" "$R/cue-survey-before.json" "$R/cue-survey-after.json" \
  "$R/cue-audio-before.json" "$R/cue-audio-after.json" "$R/cue-report.json" "$R/cue-report.txt" "$W" "$commit" ||
  rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the cue acceptance found mismatches (reports/cue-report.txt)"
fi
tc_log "cue acceptance passed: $W"
