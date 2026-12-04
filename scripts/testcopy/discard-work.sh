#!/usr/bin/env bash
# Remove working copies: only folders directly under <root>/work/ that hold
# the marker .rbx-work. To start again from a base: discard, then new-work.sh.
#   discard-work.sh --work <dir>
#   discard-work.sh --older-than <days>
# The one script that removes a folder it did not make in the same run.
# docs/library-edits.md, *Test copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: discard-work.sh --work <dir> | --older-than <days>"; }
WORK="" DAYS=""
while [ $# -gt 0 ]; do
  case $1 in
    --work) tc_value "$1" $#; WORK=$2; shift ;;
    --older-than) tc_value "$1" $#; DAYS=$2; shift ;;
    *) usage ;;
  esac
  shift
done
if [ -n "$WORK" ] && [ -n "$DAYS" ]; then usage; fi
if [ -z "$WORK" ] && [ -z "$DAYS" ]; then usage; fi
[ -z "$DAYS" ] || [[ $DAYS =~ ^[0-9]+$ ]] || tc_die 2 "--older-than wants a whole number of days"

tc_sandbox ${WORK:+--work "$WORK"} ${DAYS:+--older-than "$DAYS"}

# ---- inside the sandbox ------------------------------------------------------

WORKS="$TC_ROOT/work"

# discard <dir>: a working copy, checked, then removed whole.
discard() {
  local given=$1 w
  [ ! -L "${given%/}" ] || tc_die 1 "$given is a symlink, not a working copy"
  w=$(tc_inside_root "$given") || exit
  [ "$(dirname -- "$w")" = "$WORKS" ] || tc_die 1 "$given is not directly under $WORKS"
  [ -d "$w" ] || tc_die 1 "$given is not a folder"
  if [ ! -f "$w/.rbx-work" ] || [ -L "$w/.rbx-work" ]; then tc_die 1 "$given holds no .rbx-work: not a working copy"; fi
  # Another file system under it (a mount, a bind of a library) is never
  # walked into.
  local mounts
  if mounts=$(tc_mounts_under "$w"); then
    tc_die 1 "$given has a mount point under it ($(head -n1 <<<"$mounts")): not removed"
  fi
  # Folders only: a file's mode is never changed (a hard link would carry the
  # change to the file's other names, which Landlock does not stop).
  find "$w" -xdev -type d -exec chmod u+w -- {} +
  rm -rf --one-file-system -- "$w"
  tc_log "discarded $w"
}

if [ -n "$WORK" ]; then
  discard "$WORK"
else
  [ -d "$WORKS" ] || exit 0
  find "$WORKS" -mindepth 1 -maxdepth 1 -type d -print0 >"$TMPDIR/works" || tc_die 1 "cannot list $WORKS"
  while IFS= read -r -d '' w; do
    [ -f "$w/.rbx-work" ] || continue
    # The marker changes with every add: its age is the working copy's.
    if [ "$DAYS" -eq 0 ] || [ -n "$(find "$w/.rbx-work" -maxdepth 0 -mtime "+$((DAYS - 1))" -print)" ]; then
      discard "$w"
    fi
  done <"$TMPDIR/works"
fi
TC_DONE=1
