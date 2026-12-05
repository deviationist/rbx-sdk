#!/usr/bin/env bash
# The acceptance set: add generated tracks (and any --audio file) to a fresh
# working copy, check every outcome, and read them back.
#   add.sh --work <dir> --tool <rbx-addtrack> --library-prefix <prefix>
#          [--audio <file>]... [--passphrase-file <file>]
# <prefix> is the folder on the rekordbox machine the test audio goes to (an
# absolute path there, never the music folders); the map is
# <prefix>=<work>/audio. Writes reports/accept-report.json and
# reports/accept-summary.txt; exit 1 on any mismatch. A working copy of a
# fixture base needs no --passphrase-file: its own fixture.passphrase is used.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: add.sh --work <dir> --tool <path> --library-prefix <prefix> [--audio <file>]... [--passphrase-file <file>]"; }
WORK="" TOOL="" PREFIX="" PASS=""
AUDIO=()
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --library-prefix) tc_value "$1" $#; PREFIX=$2; shift ;;
    --audio) tc_value "$1" $#; AUDIO+=("$2"); shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$WORK" ] && [ -n "$TOOL" ] && [ -n "$PREFIX" ]; } || usage
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
prefix_re='^(/|[A-Za-z]:/)[^;=\\]*$'
if ! [[ $PREFIX =~ $prefix_re ]]; then
  tc_die 2 "--library-prefix must be an absolute path (/... or X:/...) without ;, = or backslash"
fi
args=(--work "$WORK" --tool "$TOOL" --library-prefix "$PREFIX")
declare -A seen=()
for i in "${!AUDIO[@]}"; do
  AUDIO[i]=$(tc_readable_file --audio "${AUDIO[$i]}")
  b=$(basename -- "${AUDIO[$i]}")
  [ -z "${seen[$b]:-}" ] || tc_die 2 "two --audio files are named $b"
  seen[$b]=1
  args+=(--audio "${AUDIO[$i]}")
done
pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")

tc_sandbox "${args[@]}" "${pass_args[@]}"

# ---- inside the sandbox ------------------------------------------------------

W=$(tc_inside_root "$WORK") || exit
[ "$(dirname -- "$W")" = "$TC_ROOT/work" ] || tc_die 1 "$WORK is not a working copy under $TC_ROOT/work"
M=$(tc_exact "$W/.rbx-work") || exit
DB=$(tc_exact "$W/library/master.db") || exit
R=$(tc_exact "$W/reports") || exit
A=$(tc_exact "$W/audio") || exit
tc_exact "$W/library/share" >/dev/null || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work: make one with new-work.sh"
[ "$(tc_marker_get "$M" state)" = ready ] ||
  tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)': an add did not finish; discard it and make a new working copy"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
if [ "$(tc_marker_get "$M" adds)" != 0 ] || [ -n "$(ls -A "$A")" ] || [ -e "$R/manifest.json" ]; then
  tc_die 1 "$WORK already ran the acceptance; make a new working copy"
fi
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi
case $A in *\;* | *=*) tc_die 1 "the working copy's path holds ; or =, which a path map cannot carry" ;; esac
# An --audio file is only read (copied in); it may sit in a protected folder.
# From here on the working copy is the record of this run: nothing is
# removed on failure. A failed run leaves audio/ filled, so a second run
# refuses: discard the working copy and make a new one.
TC_DONE=1

tool() { tc_tool "$TOOL" "$@"; }

tc_log "the library's keys"
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/keys-before.json" || tc_die 1 "keys failed"
tc_log "generating the audio"
tc_py gen-audio "$A" "$R/keys-before.json" "$PREFIX" "$R/manifest.json" "${AUDIO[@]}"
for a in "${AUDIO[@]}"; do
  tc_copy "$a" "$A/extra/$(basename -- "$a")"
done

map="$PREFIX=$A"
mismatch=0
tc_py steps "$R/manifest.json" >"$TMPDIR/steps" || tc_die 1 "cannot read the step list"
# The step list on fd 3, so nothing in the loop can read it from stdin.
while IFS=$'\t' read -r -u 3 i file row_only; do
  flags=()
  [ "$row_only" = 0 ] || flags=(--row-only)
  before=$(tc_marker_get "$M" master_sha256)
  tc_marker_set "$M" state adding
  rc=0
  tool add --db "$DB" --path-map "$map" "${flags[@]}" "${pass_args[@]}" --json -- "$file" >"$R/add-$i.json" || rc=$?
  after=$(tc_sha "$DB")
  case $rc in
    0)
      tc_marker_set "$M" master_sha256 "$after"
      tc_marker_set "$M" adds "$(($(tc_marker_get "$M" adds) + 1))"
      tc_marker_set "$M" state ready
      ;;
    1)
      [ "$after" = "$before" ] || tc_die 1 "a refused add changed library/master.db; the working copy stays marked 'adding'"
      tc_marker_set "$M" state ready
      ;;
    *)
      cat "$R/add-$i.json" >&2
      tc_die 1 "the add of $file failed (exit $rc); the working copy stays marked 'adding': discard it"
      ;;
  esac
  tc_py check-add "$R/manifest.json" "$i" "$R/add-$i.json" "$R/results.jsonl" || mismatch=1
done 3<"$TMPDIR/steps"

tc_py ids "$R/results.jsonl" >"$TMPDIR/ids" || tc_die 1 "cannot read the results"
mapfile -t ids <"$TMPDIR/ids"
if [ "${#ids[@]}" -gt 0 ]; then
  tool readback --db "$DB" "${pass_args[@]}" --json -- "${ids[@]}" >"$R/readback.json" || mismatch=1
else
  : >"$R/readback.json"
fi
tool keys --db "$DB" "${pass_args[@]}" --json >"$R/keys-after.json" || tc_die 1 "keys failed"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
rc=0
tc_py report "$R/manifest.json" "$R/results.jsonl" "$R/readback.json" "$R/keys-before.json" \
  "$R/keys-after.json" "$R/accept-report.json" "$R/accept-summary.txt" "$W" "$commit" || rc=$?
if [ "$rc" -ne 0 ] || [ "$mismatch" -ne 0 ]; then
  tc_die 1 "the acceptance found mismatches (reports/accept-summary.txt)"
fi
tc_log "acceptance passed: $W"
