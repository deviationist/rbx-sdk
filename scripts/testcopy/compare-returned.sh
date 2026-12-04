#!/usr/bin/env bash
# Compare the library the operator copied back from the rekordbox machine
# (<work>/returned/: master.db and share/) with the working copy's: every
# table (djmdKey included) and the added tracks' analysis files. Reads only.
#   compare-returned.sh --work <dir> --tool <rbx-addtrack> [--passphrase-file <file>]
# Writes reports/returned-<UTC stamp>.json and .txt and prints the report.
# docs/library-edits.md, *Test copies*.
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
M="$W/.rbx-work"
R="$W/reports"
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work"
[ "$(tc_sha "$W/library/master.db")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts"
[ -f "$R/accept-report.json" ] || tc_die 1 "no reports/accept-report.json: run add.sh first"
RET="$W/returned/master.db"
if [ ! -f "$RET" ] || [ -L "$RET" ]; then tc_die 1 "no returned/master.db: copy the test account's library folder back first"; fi

stamp=$(date -u +%Y%m%dT%H%M%SZ)
out="$R/returned-$stamp"
[ ! -e "$out.json" ] || tc_die 1 "$out.json exists"
tc_made "$out.json"
rc=0
tc_tool "$TOOL" diff --db "$RET" --against "$W/library/master.db" "${pass_args[@]}" --json >"$out.json" || rc=$?
[ "$rc" -le 1 ] || { cat "$out.json" >&2; tc_die 1 "the diff failed (exit $rc)"; }
tc_made "$out.txt"
tc_py returned-report "$out.json" "$R/accept-report.json" "$out.txt"
TC_DONE=1
tc_log "report: $out.txt"
