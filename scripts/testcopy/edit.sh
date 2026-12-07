#!/usr/bin/env bash
# The edit acceptance set: edit the tracks add.sh added (and a fixture base's
# first track) with the tool's `edit` (the fields, the analysis lock) and
# `my-tags` (a track's My Tags), one step at a time, and check each step
# whole.
#   edit.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>]
# Once per working copy, after a passing add.sh; it must be marked ready with
# its recorded SHA-256. Before each step, library/ is copied to
# snapshots/edit-<step>/; the step's edit runs with the working copy marked
# `editing` (`ready` again after it, with the new SHA-256; a refusal must
# leave the SHA-256 unchanged); then the tool's quick-check (the copy
# reopened and decrypted), its diff against the snapshot (only what an edit
# may change; the share folder must stay byte for byte) and the read-back of
# the track. The first step is the in-use case: an empty master.db-journal
# beside the copy must give not_at_rest and leave the SHA-256 unchanged; the
# script removes the file, however the run ends. The key steps write the
# edited key into the track's own file under audio/ with the tool's
# write-key, as rb does, and read it back. The My Tag steps take their tag
# ids from the library's catalog (the tool's `my-tags --list`); a library
# with fewer than two tags gets only the refusals of an unknown tag and a
# category's id. Writes
# reports/edit-report.json and reports/edit-report.txt; exit 1 on any
# mismatch. A working copy of a fixture base needs no --passphrase-file.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: edit.sh --work <dir> --tool <path> [--passphrase-file <file>]"; }
WORK="" TOOL="" PASS=""
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$WORK" ] && [ -n "$TOOL" ]; } || usage
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")

tc_sandbox --work "$WORK" --tool "$TOOL" "${pass_args[@]}"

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
[ -f "$R/accept-report.json" ] || tc_die 1 "$WORK has no reports/accept-report.json: run add.sh first"
[ "$(tc_py field "$R/accept-report.json" ok)" = true ] ||
  tc_die 1 "the add acceptance of $WORK did not pass: edit.sh runs after a passing add.sh"
# A working copy made before the marker counted edits has no edits= line: 0.
edits_done=$(tc_marker_count "$M" edits) || exit
if [ "$edits_done" != 0 ] || [ -e "$R/edit-plan.json" ] || compgen -G "$S/edit-*" >/dev/null; then
  tc_die 1 "$WORK already ran the edit acceptance; make a new working copy"
fi
[ ! -e "$JOURNAL" ] || tc_die 1 "library/master.db-journal exists: the library is in use"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
case $A in *\;* | *=*) tc_die 1 "the working copy's path holds ; or =, which a path map cannot carry" ;; esac
base_json=-
if [ "$(tc_marker_get "$M" fixture)" = 1 ]; then
  base_json=$(tc_exact "$TC_ROOT/bases/$(tc_marker_get "$M" base)/base.json") || exit
fi
# From here on the working copy is the record of this run: nothing is
# removed on failure, and a second run refuses.
TC_DONE=1
[ -d "$S" ] || tc_mkdir "$S"

tool() { tc_tool "$TOOL" "$@"; }

tc_log "the library's keys, and the edit set"
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/edit-keys.json" || tc_die 1 "keys failed"
tool my-tags --db "$DB" --list "${pass_args[@]}" --json >"$R/edit-my-tags.json" || tc_die 1 "my-tags --list failed"
tc_py edit-plan "$R/accept-report.json" "$R/edit-keys.json" "$R/edit-my-tags.json" "$base_json" "$A" "$R/edit-plan.json"
tc_py audio-sums "$A" "$R/edit-audio-before.json"
map="$(tc_py field "$R/edit-plan.json" library_prefix)=$A"
# The id the set takes as unknown must not be a track here.
unknown=$(tc_py field "$R/edit-plan.json" unknown_id)
tool readback --db "$DB" "${pass_args[@]}" --json -- "$unknown" >"$R/edit-unknown-readback.json" || true
[ -z "$(tc_py field "$R/edit-unknown-readback.json" tracks.0.details)" ] ||
  tc_die 1 "the id the edit set takes as unknown ($unknown) is a track in this library"

# snapshot <dir>: library/ as it is now (master.db and share/).
snapshot() {
  tc_mkdir "$1"
  tc_cp -- "$DB" "$1/master.db" || tc_die 1 "cannot snapshot library/master.db"
  tc_cp -R -- "$LIB/share" "$1/share" || tc_die 1 "cannot snapshot library/share"
}

mismatch=0
tc_py edit-steps "$R/edit-plan.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the edit set"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i name kind id; do
  tc_log "step $i: $name (track $id)"
  snap="$S/edit-$(printf %02d "$i")-$name"
  snapshot "$snap"
  tc_py audio-sums "$LIB/share" "$R/edit-$i-share-before.json"
  mapfile -t edits < <(tc_py edit-args "$R/edit-plan.json" "$i")
  if [ "$kind" = my_tags ]; then
    # One call: the operation, then the tag ids (none is a call too).
    call=(my-tags --db "$DB" --id "$id" --op "${edits[0]}" --path-map "$map" "${pass_args[@]}" --json -- "${edits[@]:1}")
    made=1
  else
    call=(edit --db "$DB" --id "$id")
    for e in "${edits[@]}"; do call+=(--set "$e"); done
    call+=(--path-map "$map" "${pass_args[@]}" --json)
    made=${#edits[@]}
  fi
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state editing
  if [ "$kind" = in_use ]; then
    # Removed however the run ends, from here until it is removed below.
    tc_drop_on_exit "$JOURNAL"
    : >"$JOURNAL"
  fi
  rc=0
  tool "${call[@]}" >"$R/edit-$i.json" || rc=$?
  if [ "$kind" = in_use ]; then
    rm -f -- "$JOURNAL"
    tc_keep_on_exit
    [ "$rc" = 1 ] && [ "$(tc_py field "$R/edit-$i.json" outcomes.0.reason)" = not_at_rest ] ||
      tc_die 1 "the in-use case was not refused as not_at_rest (exit $rc); the working copy stays marked 'editing'"
  fi
  after=$(tc_sha "$DB")
  case $rc in
    0)
      tc_marker_set "$M" master_sha256 "$after"
      edits_done=$(tc_marker_count "$M" edits) || exit
      tc_marker_set "$M" edits "$((edits_done + made))"
      tc_marker_set "$M" state ready
      ;;
    1)
      [ "$after" = "$before" ] || tc_die 1 "a refused edit changed library/master.db; the working copy stays marked 'editing'"
      tc_marker_set "$M" state ready
      ;;
    *)
      cat "$R/edit-$i.json" >&2
      tc_die 1 "step $name failed (exit $rc); the working copy stays marked 'editing': discard it"
      ;;
  esac
  if [ "$kind" = key_tag ]; then
    # The key tag, as rb writes it: the edited name into the track's own
    # file, after the library edit. The library is not touched.
    if tc_py key-tag "$R/edit-plan.json" "$i" "$R/edit-$i.json" >"$TMPDIR/tag"; then
      IFS=$'\t' read -r file key <"$TMPDIR/tag"
      file=$(tc_inside_root "$file") || exit
      case $file in "$A"/*) ;; *) tc_die 1 "the key tag's file $file is not under the working copy's audio/" ;; esac
      tc_py audio-facts "$file" "$R/edit-$i-audio-before.json"
      tool write-key --work "$W" --file "$file" --key "$key" --json >"$R/edit-$i-write-key.json" || true
      tool read-key --file "$file" --json >"$R/edit-$i-read-key.json" || true
      tc_py audio-facts "$file" "$R/edit-$i-audio-after.json"
      [ "$(tc_sha "$DB")" = "$after" ] || tc_die 1 "the key tag write changed library/master.db"
    else
      mismatch=1
    fi
  fi
  tool quick-check --db "$DB" "${pass_args[@]}" --json >"$R/edit-$i-quick.json" || true
  drc=0
  tool diff --db "$DB" --against "$snap/master.db" "${pass_args[@]}" --json >"$R/edit-$i-diff.json" || drc=$?
  [ "$drc" -le 1 ] || mismatch=1
  tool readback --db "$DB" "${pass_args[@]}" --json -- "$id" >"$R/edit-$i-readback.json" || true
  tc_py audio-sums "$LIB/share" "$R/edit-$i-share-after.json"
  tc_py check-edit "$R/edit-plan.json" "$i" "$R" "$R/edit-results.jsonl" || mismatch=1
done 3<"$TMPDIR/steps"

tc_py audio-sums "$A" "$R/edit-audio-after.json"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py edit-report "$R/edit-plan.json" "$R/edit-results.jsonl" "$R/edit-audio-before.json" \
  "$R/edit-audio-after.json" "$R/edit-report.json" "$R/edit-report.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the edit acceptance found mismatches (reports/edit-report.txt)"
fi
tc_log "edit acceptance passed: $W"
