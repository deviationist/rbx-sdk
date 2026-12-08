#!/usr/bin/env bash
# The Reload Tag acceptance set: reload tracks' rows from their own files'
# tags in a working copy with the tool's `reload-tags`, one step at a time,
# and check each step whole.
#   reload.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] <track id>...
# Once per working copy, which must be marked ready with its recorded
# SHA-256. The track ids given are tracks whose files are not here (an
# add.sh track, stored under its library prefix; a base track): each must be
# refused file_unreachable. Reload Tag reads the stored path only, so the
# script makes its own two tracks: lib/tc.py writes two AIFF files into
# audio/reload/ (the reload track, tagged with a title, an artist, an album,
# a genre, a comment, a key as the library names it and the JPEG as front
# cover; the key track, the same key spelled in the other notation), and
# the tool's `add` adds each with no path map (marked `adding`, then
# `ready`), so its stored path is its local path. From the first reload to
# the last an inotify watch on audio/reload/ (`tc.py watch`) must see no
# write. Before each step, library/ is copied to snapshots/reload-<step>/;
# the step's reload runs with the working copy marked `reloading` (`ready`
# again after it, with the new SHA-256: a reload always writes the row; a
# refusal must leave the SHA-256 unchanged); then the tool's quick-check, its
# diff against the snapshot (only the reload set of the track's row, the
# bookkeeping, the counter, new lookup rows exactly the outcome's new_rows,
# and for a cover filed its three files), the read-back of the track (its
# tags' values), the SHA-256 of every file under library/share/, and each
# reload file's size, times, inode and SHA-256 (unchanged). The steps: the
# in-use case (an empty master.db-journal beside the copy, removed however
# the run ends), a reload of the reload track as added (nothing to change),
# after edits of its title, artist and genre (the tags' values back), after
# a clear of its artwork (the file's picture filed), the key track (a new
# djmdKey row named as its tag spells the key: decision 9), each id given
# (file_unreachable; with add.sh's library prefix as the path map, its
# local path named), and an id no live track has (not_found). The audio
# under audio/ must not change. Writes reports/reload-report.json and
# reports/reload-report.txt; exit 1 on any mismatch. A working copy of a
# fixture base needs no --passphrase-file. docs/library-edits.md, *Test
# copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: reload.sh --work <dir> --tool <path> [--passphrase-file <file>] <track id>..."; }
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
{ [ -n "$WORK" ] && [ -n "$TOOL" ] && [ "${#IDS[@]}" -ge 1 ]; } || usage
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
RL=$(tc_exact "$A/reload") || exit
S=$(tc_exact "$W/snapshots") || exit
SHARE=$(tc_exact "$LIB/share") || exit
JOURNAL=$(tc_exact "$LIB/master.db-journal") || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work: make one with new-work.sh"
[ "$(tc_marker_get "$M" state)" = ready ] ||
  tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)': a step did not finish; discard it and make a new working copy"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
# A working copy made before the marker counted reloads has no reloads=
# line: 0.
reloads_done=$(tc_marker_count "$M" reloads) || exit
if [ "$reloads_done" != 0 ] || [ -e "$R/reload-plan.json" ] || compgen -G "$S/reload-*" >/dev/null ||
  [ -e "$RL" ] || [ -L "$RL" ]; then
  tc_die 1 "$WORK already ran the reload acceptance; make a new working copy"
fi
if [ ! -d "$SHARE" ] || [ -L "$SHARE" ]; then tc_die 1 "library/share is not a plain folder"; fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
# add.sh's library prefix, when it ran: the path map that names an add.sh
# track's local path in its refusal (Reload Tag never reads it).
prefix=-
map_args=()
if [ -f "$R/accept-report.json" ]; then
  prefix=$(tc_py field "$R/accept-report.json" library_prefix)
  case $A in *\;* | *=*) tc_die 1 "the working copy's path holds ; or =, which a path map cannot carry" ;; esac
  [ -z "$prefix" ] || map_args=(--path-map "$prefix=$A")
  [ -n "$prefix" ] || prefix=-
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"
printf '%s\n' "${IDS[@]}" >"$R/reload-ids.txt"

tool() { tc_tool "$TOOL" "$@"; }

tc_log "the reload set's two files, added with no path map"
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/reload-keys.json" || tc_die 1 "keys failed"
tc_mkdir "$RL"
tc_py gen-reload "$RL" "$R/reload-keys.json" "$R/reload-manifest.json"
for name in reload key; do
  file="$RL/rbx $name.aiff"
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state adding
  rc=0
  tool add --db "$DB" --row-only "${pass_args[@]}" --json -- "$file" >"$R/reload-add-$name.json" || rc=$?
  [ "$rc" = 0 ] || {
    cat "$R/reload-add-$name.json" >&2
    tc_die 1 "the add of $file did not add it (exit $rc); the working copy stays marked 'adding'"
  }
  tc_marker_set "$M" master_sha256 "$(tc_sha "$DB")"
  [ "$(tc_marker_get "$M" master_sha256)" != "$before" ] || tc_die 1 "the add of $file wrote nothing"
  tc_marker_set "$M" adds "$(($(tc_marker_count "$M" adds) + 1))"
  tc_marker_set "$M" state ready
done

# The id the set takes as unknown: a number that is none of the ids given.
# It is read back with them: each id given must be a track, and it must not.
unknown=999999999
while [ -n "${seen[$unknown]:-}" ]; do unknown=$((unknown - 1)); done
tool readback --db "$DB" "${pass_args[@]}" --json -- "${IDS[@]}" "$unknown" >"$R/reload-tracks.json" || true
tc_py reload-plan "$R/reload-manifest.json" "$R" "$R/reload-ids.txt" "$R/reload-tracks.json" "$prefix" "$A" \
  "$R/reload-plan.json"
tc_py audio-sums "$A" "$R/reload-audio-before.json"
mapfile -t files < <(tc_py reload-files "$R/reload-manifest.json")

# snapshot <dir>: library/ as it is now (master.db and share/).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$SHARE" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

# facts <i> <before|after>: each reload file's size, times, inode and SHA-256.
facts() {
  local f
  for f in "${files[@]}"; do
    tc_py file-facts "$f" "$R/reload-$1-file-$(basename -- "$f" .aiff | sed 's/^rbx //')-$2.json"
  done
}

# The watch, armed before the first reload and stopped after the last (and
# however the run ends). Python itself is the background job (not tc_py, a
# function, which would run in a subshell), so $! is the watch.
python3 -I -B "$TC_PY" watch "$RL" "$TMPDIR/watch-armed" "$R/reload-watch.json" &
watcher=$!
tc_stop_on_exit "$watcher"
for _ in $(seq 100); do
  [ ! -e "$TMPDIR/watch-armed" ] || break
  sleep 0.1
done
[ -e "$TMPDIR/watch-armed" ] || tc_die 1 "the inotify watch on audio/reload/ did not start"

mismatch=0
tc_py reload-steps "$R/reload-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the reload set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name kind id; do
  tc_log "step $i: $name (track $id)"
  mapfile -t prep < <(tc_py reload-prep "$R/reload-plan.json" "$i")
  if [ "${#prep[@]}" -gt 0 ]; then
    # The edits before the reload: each must change the track.
    call=(edit --db "$DB" --id "$id")
    for e in "${prep[@]}"; do call+=(--set "$e"); done
    tc_marker_set "$M" state reloading
    rc=0
    tool "${call[@]}" "${pass_args[@]}" --json >"$R/reload-$i-prep.json" || rc=$?
    [ "$rc" = 0 ] || {
      cat "$R/reload-$i-prep.json" >&2
      tc_die 1 "the edits before step $name did not go through (exit $rc); the working copy stays marked 'reloading'"
    }
    tc_marker_set "$M" master_sha256 "$(tc_sha "$DB")"
    tc_marker_set "$M" edits "$(($(tc_marker_count "$M" edits) + ${#prep[@]}))"
    tc_marker_set "$M" state ready
  fi
  snap="$S/reload-$(printf %02d "$i")-$name"
  snapshot "$snap"
  tc_py tree-sums "$SHARE" "$R/reload-$i-share-before.json"
  facts "$i" before
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state reloading
  if [ "$kind" = in_use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool reload-tags --db "$DB" --id "$id" "${map_args[@]}" "${pass_args[@]}" --json >"$R/reload-$i.json" || rc=$?
  if [ "$kind" = in_use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/reload-$i.json" outcome.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'reloading'"
  fi
  after=$(tc_sha "$DB")
  status=$(tc_py reload-status "$R/reload-$i.json")
  if [ "$rc" = 0 ] && [ "$status" = reloaded ]; then
    tc_marker_set "$M" master_sha256 "$after"
    reloads_done=$(tc_marker_count "$M" reloads) || exit
    tc_marker_set "$M" reloads "$((reloads_done + 1))"
  elif [ "$rc" = 1 ] && [ "$status" = refused ]; then
    [ "$after" = "$before" ] ||
      tc_die 1 "a refused reload changed library/master.db; the working copy stays marked 'reloading'"
  else
    cat "$R/reload-$i.json" >&2
    tc_die 1 "step $name failed (exit $rc); the working copy stays marked 'reloading': discard it"
  fi
  tc_marker_set "$M" state ready
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/reload-$i-quick.json" || true
  drc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/reload-$i-diff.json" || drc=$?
  [ "$drc" -le 1 ] || mismatch=1
  tool readback --db "$DB" "${pass_args[@]}" --json -- "$id" >"$R/reload-$i-readback-after.json" || true
  tc_py tree-sums "$SHARE" "$R/reload-$i-share-after.json"
  facts "$i" after
  tc_py check-reload "$R/reload-plan.json" "$i" "$R" || mismatch=1
done 3<"$TMPDIR/steps"

kill -TERM "$watcher"
wait "$watcher" || tc_die 1 "the inotify watch on audio/reload/ failed"
tc_stopped
tc_py audio-sums "$A" "$R/reload-audio-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py reload-report "$R/reload-plan.json" "$R/reload-results.jsonl" "$R/reload-audio-before.json" \
  "$R/reload-audio-after.json" "$R/reload-watch.json" "$R/reload-report.json" "$R/reload-report.txt" "$W" "$commit" ||
  rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the reload acceptance found mismatches (reports/reload-report.txt)"
fi
tc_log "reload acceptance passed: $W"
