#!/usr/bin/env bash
# Take a frozen base from a library COPY (the golden tests' frozen copy, the
# file RBX_GOLDEN_MASTER_DB names; never the live library).
#   take-base.sh --db <copy> --name <name> --tool <rbx-addtrack> [--settle-secs N]
#                [--passphrase-file <file>]
# Needs RBX_TESTCOPY_PROTECTED and RBX_TESTCOPY_PARTIAL_SUFFIXES; writes only
# <root>/bases/<name>/ (read-only once taken). Prints the base's path.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: take-base.sh --db <copy> --name <name> --tool <path> [--settle-secs N] [--passphrase-file <file>]"; }
DB="" NAME="" TOOL="" SETTLE=60 PASS=""
while [ $# -gt 0 ]; do
  case $1 in
    --db) tc_value "$1" $#; DB=$2; shift ;;
    --name) tc_value "$1" $#; NAME=$2; shift ;;
    --tool) tc_value "$1" $#; TOOL=$2; shift ;;
    --settle-secs) tc_value "$1" $#; SETTLE=$2; shift ;;
    --passphrase-file) tc_value "$1" $#; PASS=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$DB" ] && [ -n "$NAME" ] && [ -n "$TOOL" ]; } || usage
tc_name --name "$NAME"
[[ $SETTLE =~ ^[0-9]+$ ]] || tc_die 2 "--settle-secs wants a whole number of seconds"
DB=$(tc_readable_file --db "$DB")
TOOL=$(tc_tool_path "$TOOL")
[ -z "$PASS" ] || PASS=$(tc_readable_file --passphrase-file "$PASS")
[ -n "${RBX_TESTCOPY_PARTIAL_SUFFIXES:-}" ] ||
  tc_die 30 "RBX_TESTCOPY_PARTIAL_SUFFIXES is not set or empty: the :-separated suffixes of a sync tool's partial files, or none"

pass_args=()
[ -z "$PASS" ] || pass_args=(--passphrase-file "$PASS")
TC_PASS=(RBX_TESTCOPY_PARTIAL_SUFFIXES)
tc_sandbox --db "$DB" --name "$NAME" --tool "$TOOL" --settle-secs "$SETTLE" "${pass_args[@]}"

# ---- inside the sandbox ------------------------------------------------------

tc_not_protected "$DB"
BASES=$(tc_exact "$TC_ROOT/bases") || exit
BASE=$(tc_exact "$BASES/$NAME") || exit
[ -d "$BASES" ] || tc_mkdir "$BASES"
[ ! -e "$BASE" ] || tc_die 1 "base $NAME exists at $BASE: bases are never written again"
TMP=$(mktemp -d "$TMPDIR/take-base.XXXXXX")

check() { # <out>: source-check of the source
  local rc=0
  tc_tool "$TOOL" source-check --db "$DB" --settle-secs "$SETTLE" \
    --partial-suffixes "$RBX_TESTCOPY_PARTIAL_SUFFIXES" --json >"$1" || rc=$?
  if [ "$rc" -ne 0 ]; then
    cat "$1" >&2
    tc_die 1 "the source is not a frozen library copy at rest (source-check exit $rc)"
  fi
}

tc_log "source-check of $DB"
check "$TMP/before.json"
tc_mkdir "$BASE"
tc_copy "$DB" "$BASE/master.db"
chmod 600 -- "$BASE/master.db"
check "$TMP/after.json"
tc_py same-source "$TMP/before.json" "$TMP/after.json" || tc_die 1 "the source changed while it was copied"
src_sha=$(tc_py field "$TMP/before.json" sha256)
copy_sha=$(tc_sha "$BASE/master.db")
[ "$copy_sha" = "$src_sha" ] || tc_die 1 "the copy's SHA-256 ($copy_sha) is not the source's ($src_sha)"

tc_log "quick-check of the copy, alone"
rc=0
tc_tool "$TOOL" quick-check --db "$BASE/master.db" "${pass_args[@]}" --json >"$TMP/quick.json" || rc=$?
[ "$rc" -eq 0 ] || { cat "$TMP/quick.json" >&2; tc_die 1 "the copied master.db fails quick_check alone (exit $rc)"; }

links() { # every file of the base has one hard link
  local f n list="$TMP/files"
  # The list first, so a find that fails (an unreadable folder) stops the run.
  find "$BASE" -type f -print0 >"$list" || tc_die 1 "cannot list every file of $BASE"
  while IFS= read -r -d '' f; do
    n=$(stat -c %h -- "$f")
    [ "$n" -eq 1 ] || tc_die 1 "$f has $n hard links: a mode change would reach another file"
  done <"$list"
}
links
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
tc_made "$BASE/base.json"
tc_py base-json "$BASE/base.json" "$NAME" "$DB" "$TMP/before.json" "$TMP/quick.json" "$copy_sha" \
  "$commit" "$(date -u +%FT%TZ)"
tc_made "$BASE/SHA256SUMS"
(cd "$BASE" && sha256sum -- master.db base.json >SHA256SUMS)
links
chmod -R a-w -- "$BASE"
rm -rf -- "$TMP"
TC_DONE=1
tc_log "base $NAME taken: $(tc_py field "$BASE/base.json" tracks) tracks"
printf '%s\n' "$BASE"
