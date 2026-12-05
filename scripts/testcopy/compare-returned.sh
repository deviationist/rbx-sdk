#!/usr/bin/env bash
# Compare the library the operator copied back from the rekordbox machine
# (<work>/returned/: master.db and share/) with the working copy's: every
# table (djmdKey included) and the added tracks' analysis files. Reads only.
#   compare-returned.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>]
# Writes reports/returned-<UTC stamp>.json and .txt and prints the report. A
# working copy of a fixture base needs no --passphrase-file: its own
# fixture.passphrase is used. docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: compare-returned.sh --work <dir> --tool <path> [--passphrase-file <file>]"; }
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
R=$(tc_exact "$W/reports") || exit
DB=$(tc_exact "$W/library/master.db") || exit
tc_exact "$W/library/share" >/dev/null || exit
# returned/ must be the working copy's own folder, not a link to a library.
tc_exact "$W/returned" >/dev/null || exit
RET=$(tc_exact "$W/returned/master.db") || exit
tc_exact "$W/returned/share" >/dev/null || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts"
[ -f "$R/accept-report.json" ] || tc_die 1 "no reports/accept-report.json: run add.sh first"
[ -f "$RET" ] || tc_die 1 "no returned/master.db: copy the test account's library folder back first"
if [ "${#pass_args[@]}" -eq 0 ]; then
  P=$(tc_work_passphrase "$W" "$M") || exit
  [ -z "$P" ] || pass_args=(--passphrase-file "$P")
fi

stamp=$(date -u +%Y%m%dT%H%M%SZ)
out="$R/returned-$stamp"
[ ! -e "$out.json" ] || tc_die 1 "$out.json exists"
# From here on the diff's JSON is the record: it is kept whatever follows.
TC_DONE=1
rc=0
tc_tool "$TOOL" diff --db "$RET" --against "$DB" "${pass_args[@]}" --json >"$out.json" || rc=$?
[ "$rc" -le 1 ] || { cat "$out.json" >&2; tc_die 1 "the diff failed (exit $rc); its output is in $out.json"; }
tc_py returned-report "$out.json" "$R/accept-report.json" "$out.txt" ||
  tc_die 1 "the report could not be written; the diff is in $out.json"
tc_log "report: $out.txt"
