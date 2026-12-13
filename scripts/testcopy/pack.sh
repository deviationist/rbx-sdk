#!/usr/bin/env bash
# Build the outbox for the rekordbox machine from a working copy (never from
# a base): outbox/library/master.db, outbox/library/share/, outbox/audio/
# laid out by each added track's stored path, outbox/usb/ (the working
# copy's usb/ as it is, hidden files included, when it holds anything: an
# export to write to a stick set aside for the player check), CHECKLIST.txt
# and SHA256SUMS.
# Nothing renames over a master.db. A working copy of a fixture base
# (fixture=1 in .rbx-work, a base.json that says fixture, or a
# fixture.passphrase in it) is refused: rekordbox cannot open it. So is an
# edited or deleted one, or one whose playlists, artwork or cues were changed,
# whose tracks were reloaded or that usb.sh exported (edits, deletes,
# playlists, artworks, reloads, cues or usb_exports in .rbx-work, snapshots/
# (snapshots/cue-* among them), or the edit, delete, playlist, artwork,
# reload, cue or USB acceptance's first report): this round packs adds only.
# A usb/ holding anything but files and folders is refused, and so is one
# holding an interrupted export (.rbxport-publication*, .rbxport-staging-*
# or .rbxport-retired-* at its top).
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
M=$(tc_exact "$W/.rbx-work") || exit
R=$(tc_exact "$W/reports") || exit
O=$(tc_exact "$W/outbox") || exit
DB=$(tc_exact "$W/library/master.db") || exit
SHARE=$(tc_exact "$W/library/share") || exit
tc_exact "$W/audio" >/dev/null || exit
[ -f "$M" ] || tc_die 1 "$WORK holds no .rbx-work"
base_json=$(tc_exact "$TC_ROOT/bases/$(tc_marker_get "$M" base)/base.json") || exit
# A fixture base's working copy, by any of its three marks.
fixture=""
if [ "$(tc_marker_get "$M" fixture)" = 1 ]; then
  fixture="its .rbx-work says fixture=1"
elif [ -f "$base_json" ] && [ "$(tc_py field "$base_json" fixture)" = true ]; then
  fixture="its base's base.json says fixture"
elif [ -e "$W/fixture.passphrase" ] || [ -L "$W/fixture.passphrase" ]; then
  fixture="it holds fixture.passphrase"
fi
[ -z "$fixture" ] ||
  tc_die 1 "$WORK is a working copy of a fixture base ($fixture): rekordbox cannot open a fixture library (it is encrypted with the fixture passphrase, not rekordbox's), so the check on the rekordbox machine needs a base taken from a rekordbox library with take-base.sh"
[ "$(tc_marker_get "$M" state)" = ready ] || tc_die 1 "$WORK is marked '$(tc_marker_get "$M" state)', not ready"
[ "$(tc_sha "$DB")" = "$(tc_marker_get "$M" master_sha256)" ] ||
  tc_die 1 "library/master.db changed outside these scripts; discard the working copy"
# An edited or deleted working copy, or one whose playlists, artwork or cues
# were changed or whose tracks were reloaded, by any of its marks (a count
# missing from an older marker is 0).
# Each acceptance after add.sh counts in the marker, makes snapshots/ and
# writes its first report before its first step.
edited=""
for count in edits deletes playlists artworks reloads cues usb_exports; do
  n=$(tc_marker_count "$M" "$count") || exit
  [ "$n" = 0 ] || edited="${edited:+$edited, }$count=$n"
done
if [ -n "$edited" ]; then
  edited="its .rbx-work counts $edited"
elif [ -e "$W/snapshots" ] || [ -L "$W/snapshots" ]; then
  edited="it holds snapshots/"
else
  for first in edit-plan.json delete-ids.txt playlist-ids.txt artwork-plan.json reload-ids.txt cue-ids.txt \
    usb-manifest.json; do
    if [ -e "$R/$first" ] || [ -L "$R/$first" ]; then edited="it holds reports/$first"; fi
  done
fi
[ -z "$edited" ] ||
  tc_die 1 "$WORK was edited or had tracks deleted ($edited): edits, deletes, playlist changes, artwork edits, reloads, cue edits and usb.sh's exports are not packed for the rekordbox machine in this round (no rekordbox session; docs/library-edits.md, Test copies)"
[ -f "$R/accept-report.json" ] || tc_die 1 "no reports/accept-report.json: run add.sh first"
[ "$(tc_py field "$R/accept-report.json" ok)" = true ] || tc_die 1 "the acceptance found mismatches: nothing to take to the rekordbox machine"
[ ! -e "$O" ] || tc_die 1 "$O exists; discard the working copy and start again to pack anew"
[ -f "$base_json" ] || tc_die 1 "the base's base.json is missing ($base_json)"
links=$(find "$SHARE" -type l -print -quit)
[ -z "$links" ] || tc_die 1 "library/share holds a symlink ($links)"
# usb/: a working copy made before new-work.sh made it has none.
U=""
if [ -e "$W/usb" ] || [ -L "$W/usb" ]; then
  U=$(tc_exact "$W/usb") || exit
  [ -d "$U" ] || tc_die 1 "usb/ is not a folder"
  odd=$(find "$U" -mindepth 1 ! -type f ! -type d -print -quit)
  [ -z "$odd" ] || tc_die 1 "usb/ holds what is neither a file nor a folder ($odd)"
  # What an export leaves at the top of its folder while it runs: an
  # interrupted one's journal, staging folder or retired journal. A player
  # must never be given half of two generations.
  interrupted=$(find "$U" -mindepth 1 -maxdepth 1 \( -name '.rbxport-publication*' \
    -o -name '.rbxport-staging-*' -o -name '.rbxport-retired-*' \) -print -quit) ||
    tc_die 1 "cannot list usb/"
  [ -z "$interrupted" ] ||
    tc_die 1 "usb/ holds an interrupted export ($interrupted): a player must not be given it; discard the working copy and export again"
  if tc_empty_dir "$U"; then U=""; fi
fi

tc_mkdir_tree "$O"
mkdir -m 700 -- "$O/library" "$O/audio"
tc_copy "$DB" "$O/library/master.db"
tc_cp -R -- "$SHARE" "$O/library/share" || tc_die 1 "cannot copy library/share"
tc_py layout "$R/accept-report.json" >"$TMPDIR/layout" || tc_die 1 "cannot read the added tracks from the report"
while IFS=$'\t' read -r local rel; do
  src=$(tc_exact "$local") || exit
  case $src in "$W/audio/"*) ;; *) tc_die 1 "$local is not in the working copy's audio/" ;; esac
  mkdir -p -- "$(dirname -- "$O/audio/$rel")" # mode 0700: the sandbox umask
  tc_copy "$src" "$O/audio/$rel"
done <"$TMPDIR/layout"
tc_py checklist "$R/accept-report.json" "$base_json" "$TC_REPO/docs/library-edits.md" "$O/CHECKLIST.txt"
if [ -n "$U" ]; then
  tc_cp -R --preserve=timestamps -- "$U" "$O/usb" || tc_die 1 "cannot copy usb/"
  printf '\n%s\n' "usb/: an export to a folder; for the player check, copy it whole, hidden files included, to the top of a stick set aside for testing (docs/library-edits.md, The player check)." >>"$O/CHECKLIST.txt"
fi
(cd "$O" && find . -type f ! -path ./SHA256SUMS -printf '%P\0' | sort -z | xargs -0 sha256sum -- >SHA256SUMS)
TC_DONE=1
tc_log "outbox ready; copy it to the rekordbox machine and follow CHECKLIST.txt"
printf '%s\n' "$O"
