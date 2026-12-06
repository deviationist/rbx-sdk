#!/usr/bin/env bash
# The delete acceptance: remove the tracks given from a working copy's
# collection with the tool's `delete` (one transaction), and check each step
# whole.
#   delete.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>] <id>...
# Once per working copy, which must be marked ready with its recorded
# SHA-256. Three steps, each with library/ copied to snapshots/delete-<step>/
# first, the working copy marked `deleting` during the call (`ready` after
# it, with the new SHA-256; a call that removes nothing must leave the
# SHA-256 unchanged), then the tool's quick-check (the copy reopened and
# decrypted), its diff against the snapshot (only what a delete may change)
# and the read-back of the ids:
#   1. the in-use case: an empty master.db-journal beside the copy must give
#      not_at_rest with the SHA-256 unchanged; the script removes the file,
#      however the run ends;
#   2. the delete: every id removed, out of its playlists, the other entries
#      renumbered, nothing else changed; no id reads back as a track; the
#      share folder unchanged byte for byte;
#   3. the same ids again: every one not found, the SHA-256 unchanged.
# The audio under audio/ must not change. Writes reports/delete-report.json
# and reports/delete-report.txt; exit 1 on any mismatch. A working copy of a
# fixture base needs no --passphrase-file. docs/library-edits.md, *Test
# copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: delete.sh --work <dir> --tool <path> [--passphrase-file <file>] <id>..."; }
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
{ [ -n "$WORK" ] && [ -n "$TOOL" ] && [ "${#IDS[@]}" -gt 0 ]; } || usage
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
# A working copy made before the marker counted deletes has no deletes=
# line: 0.
deletes_done=$(tc_marker_count "$M" deletes) || exit
if [ "$deletes_done" != 0 ] || [ -e "$R/delete-ids.txt" ] || compgen -G "$S/delete-*" >/dev/null; then
  tc_die 1 "$WORK already ran the delete acceptance; make a new working copy"
fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
# The path map add.sh used, when it ran: only for the local paths reported.
map_args=()
if [ -f "$R/accept-report.json" ]; then
  case $A in *\;* | *=*) tc_die 1 "the working copy's path holds ; or =, which a path map cannot carry" ;; esac
  map_args=(--path-map "$(tc_py field "$R/accept-report.json" library_prefix)=$A")
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"
printf '%s\n' "${IDS[@]}" >"$R/delete-ids.txt"

tool() { tc_tool "$TOOL" "$@"; }

# snapshot <dir>: library/ as it is now (master.db and share/).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$LIB/share" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

mismatch=0
tc_py audio-sums "$A" "$R/delete-audio-before.json"

# step <index> <kind>: in_use, delete or again.
step() {
  local i=$1 kind=$2 snap before after rc status n
  tc_log "step $i: $kind (${IDS[*]})"
  snap="$S/delete-$i-$kind"
  snapshot "$snap"
  tc_py audio-sums "$LIB/share" "$R/delete-$i-share-before.json"
  tool readback --db "$DB" "${pass_args[@]}" --json -- "${IDS[@]}" >"$R/delete-$i-before.json" || true
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state deleting
  if [ "$kind" = in_use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool delete --db "$DB" "${map_args[@]}" "${pass_args[@]}" --json -- "${IDS[@]}" >"$R/delete-$i.json" || rc=$?
  if [ "$kind" = in_use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/delete-$i.json" outcome.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'deleting'"
  fi
  after=$(tc_sha "$DB")
  tc_py delete-status "$R/delete-$i.json" >"$TMPDIR/status"
  IFS=$'\t' read -r status n <"$TMPDIR/status"
  if [ "$status" = deleted ] && [ "$n" -gt 0 ]; then
    tc_marker_set "$M" master_sha256 "$after"
    deletes_done=$(tc_marker_count "$M" deletes) || exit
    tc_marker_set "$M" deletes "$((deletes_done + n))"
  elif [ "$status" = deleted ] || [ "$status" = refused ]; then
    [ "$after" = "$before" ] || tc_die 1 "a delete that removed nothing changed library/master.db; the working copy stays marked 'deleting'"
  else
    cat "$R/delete-$i.json" >&2
    tc_die 1 "the delete failed (exit $rc); the working copy stays marked 'deleting': discard it"
  fi
  tc_marker_set "$M" state ready
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/delete-$i-quick.json" || true
  rc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/delete-$i-diff.json" || rc=$?
  [ "$rc" -le 1 ] || mismatch=1
  tool readback --db "$DB" "${pass_args[@]}" --json -- "${IDS[@]}" >"$R/delete-$i-readback.json" || true
  tc_py audio-sums "$LIB/share" "$R/delete-$i-share-after.json"
  tc_py check-delete "$R" "$i" "$kind" "$R/delete-ids.txt" || mismatch=1
}

step 0 in_use
step 1 delete
step 2 again

tc_py audio-sums "$A" "$R/delete-audio-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py delete-report "$R/delete-ids.txt" "$R/delete-results.jsonl" "$R/delete-audio-before.json" \
  "$R/delete-audio-after.json" "$R/delete-report.json" "$R/delete-report.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the delete acceptance found mismatches (reports/delete-report.txt)"
fi
tc_log "delete acceptance passed: $W"
