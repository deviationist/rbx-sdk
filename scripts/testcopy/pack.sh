#!/usr/bin/env bash
# Build the outbox for the rekordbox machine from a working copy (never from
# a base): outbox/library/master.db, outbox/library/share/, outbox/audio/
# laid out by each added track's stored path, CHECKLIST.txt and SHA256SUMS.
# Nothing renames over a master.db.
#   pack.sh --work <dir>
# Prints the outbox's path. docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: pack.sh --work <dir>"; }
WORK=""
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    *) usage ;;
  esac
  shift
done
[ -n "$WORK" ] || usage

tc_sandbox --work "$WORK"

# ---- inside the sandbox ------------------------------------------------------

W=$(tc_inside_root "$WORK") || exit
[ "$(dirname -- "$W")" = "$TC_ROOT/work" ] || tc_die 1 "$WORK is not a working copy under $TC_ROOT/work (an outbox is never built from a base)"
M="$W/.rbx-work"
R="$W/reports"
O="$W/outbox"
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work"
[ "$(tc_marker_get "$M" state)" = ready ] || tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)', not ready"
[ "$(tc_sha "$W/library/master.db")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
[ -f "$R/accept-report.json" ] || tc_die 1 "no reports/accept-report.json: run add.sh first"
[ "$(tc_py field "$R/accept-report.json" ok)" = true ] || tc_die 1 "the acceptance found mismatches: nothing to take to the rekordbox machine"
[ ! -e "$O" ] || tc_die 1 "$O exists; discard the working copy and start again to pack anew"
base_json="$TC_ROOT/bases/$(tc_marker_get "$M" base)/base.json"
[ -f "$base_json" ] || tc_die 1 "the base's base.json is missing ($base_json)"
links=$(find "$W/library/share" -type l -print -quit)
[ -z "$links" ] || tc_die 1 "library/share holds a symlink ($links)"

tc_mkdir_tree "$O"
mkdir -m 700 -- "$O/library" "$O/audio"
tc_copy "$W/library/master.db" "$O/library/master.db"
tc_cp -R -- "$W/library/share" "$O/library/share" || tc_die 1 "cannot copy library/share"
while IFS=$'\t' read -r local rel; do
  src=$(tc_inside_root "$local") || exit
  case $src in "$W/audio/"*) ;; *) tc_die 1 "$local is not in the working copy's audio/" ;; esac
  mkdir -p -- "$(dirname -- "$O/audio/$rel")" # mode 0700: the sandbox umask
  tc_copy "$src" "$O/audio/$rel"
done < <(tc_py layout "$R/accept-report.json")
tc_py checklist "$R/accept-report.json" "$base_json" "$TC_REPO/docs/library-edits.md" "$O/CHECKLIST.txt"
(cd "$O" && find . -type f ! -path ./SHA256SUMS -printf '%P\0' | sort -z | xargs -0 sha256sum -- >SHA256SUMS)
TC_DONE=1
tc_log "outbox ready; copy it to the rekordbox machine and follow CHECKLIST.txt"
printf '%s\n' "$O"
