#!/usr/bin/env bash
# Take a copy of a stick's folder, as take-base.sh takes a library: the
# operator's tool, run on a stick they chose (its mount point, or a folder
# copied from it), never by a test against a real device. Mount the stick
# read-only first: a stick mounted read-write (vfat above all) gets its
# access times written as it is read.
#   take-stick.sh --from <folder> --name <name>
# Refused before anything is listed: a folder in a protected one or holding
# one, a folder holding the root, one with no PIONEER or .PIONEER folder at
# its top (not a stick's export), and one larger than the free space under
# the root.
# Lists the folder (nothing followed: every file's size, time and SHA-256),
# copies it whole, its hidden files included (PIONEER may be .PIONEER), into
# <root>/sticks/<name>/folder/ (cp --reflink=auto, times kept), lists it
# again and lists the copy: the three must be equal, or the stick changed
# while it was copied. A folder holding anything but files and folders (a
# link, a FIFO, a device) is refused before anything is copied. Then
# stick.json (the folder as given, the listing, the time (UTC), the commit),
# SHA256SUMS of every file, one hard link per file, and the whole copy
# read-only (chmod -R a-w). Only <root>/sticks/<name>/ is written, and the
# folder given is only read. usb.sh --stick <name> exports to a working
# copy's copy of it. Prints the copy's path. docs/library-edits.md, *Test
# copies*.
set -euo pipefail
# shellcheck source=lib/sandbox.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/sandbox.sh"

usage() { tc_die 2 "usage: take-stick.sh --from <folder> --name <name>"; }
FROM="" NAME=""
while [ $# -gt 0 ]; do
  case $1 in
    --from) tc_value "$1" $#; FROM=$2; shift ;;
    --name) tc_value "$1" $#; NAME=$2; shift ;;
    *) usage ;;
  esac
  shift
done
{ [ -n "$FROM" ] && [ -n "$NAME" ]; } || usage
tc_name --name "$NAME"
FROM=$(realpath -e -- "$FROM" 2>/dev/null) || tc_die 2 "--from $FROM does not exist"
[ -d "$FROM" ] || tc_die 2 "--from $FROM is not a folder"

tc_sandbox --from "$FROM" --name "$NAME"

# ---- inside the sandbox ------------------------------------------------------

tc_not_protected "$FROM"
STICKS=$(tc_exact "$TC_ROOT/sticks") || exit
STICK=$(tc_exact "$STICKS/$NAME") || exit
if _tc_within "$STICK" "$FROM"; then tc_die 1 "the copy would be inside $FROM"; fi
for p in "${TC_PROTECTED[@]}"; do
  if _tc_within "$p" "$FROM"; then tc_die 1 "$FROM holds the protected $p"; fi
done
[ ! -e "$STICK" ] || tc_die 1 "stick copy $NAME exists at $STICK: copies are never written again"
root=""
for r in PIONEER .PIONEER; do
  if [ -d "$FROM/$r" ] && [ ! -L "$FROM/$r" ]; then root=$r; fi
done
[ -n "$root" ] || tc_die 1 "$FROM holds no PIONEER or .PIONEER folder at its top: it is not a stick's export"
need=$(du -s -B1 --apparent-size -- "$FROM" | cut -f1) || tc_die 1 "cannot size $FROM"
free=$(df -B1 --output=avail -- "$TC_ROOT" | tail -n1 | tr -d ' ') || tc_die 1 "cannot read the free space under $TC_ROOT"
for n in "$need" "$free"; do
  case $n in '' | *[!0-9]*) tc_die 1 "cannot compare $FROM's size ($need) with the free space ($free)" ;; esac
done
[ "$need" -lt "$free" ] || tc_die 1 "$FROM ($need bytes) is larger than the free space under $TC_ROOT ($free bytes)"
[ -d "$STICKS" ] || tc_mkdir "$STICKS"
TMP=$(mktemp -d "$TMPDIR/take-stick.XXXXXX")

tc_log "listing $FROM"
tc_py stick-listing "$FROM" "$TMP/before.json" || tc_die 1 "$FROM cannot be copied as it is"
# A failed copy removes the copy whole.
tc_mkdir_tree "$STICK"
mkdir -m 700 -- "$STICK/folder"
tc_cp -R --preserve=timestamps -- "$FROM/." "$STICK/folder/" || tc_die 1 "cannot copy $FROM"
tc_py stick-listing "$FROM" "$TMP/after.json" || tc_die 1 "$FROM changed while it was copied"
tc_py same-stick "$TMP/before.json" "$TMP/after.json" || tc_die 1 "$FROM changed while it was copied"
tc_py stick-listing "$STICK/folder" "$TMP/copy.json" || tc_die 1 "the copy holds what is neither a file nor a folder"
tc_py same-stick "$TMP/before.json" "$TMP/copy.json" || tc_die 1 "the copy is not the folder as listed"

tc_one_link "$STICK"
commit=$(git -C "$TC_REPO" rev-parse HEAD 2>/dev/null || echo unknown)
tc_py stick-json "$STICK/stick.json" "$NAME" "$FROM" "$TMP/before.json" "$commit" "$(date -u +%FT%TZ)"
(cd "$STICK" && find folder -type f -print0 | sort -z | xargs -0 -r sha256sum -- >SHA256SUMS) ||
  tc_die 1 "cannot write SHA256SUMS"
chmod -R a-w -- "$STICK"
rm -rf -- "$TMP"
TC_DONE=1
tc_log "stick $NAME taken: $(tc_py field "$STICK/stick.json" files) files, roots: $(tc_py field "$STICK/stick.json" roots)"
printf '%s\n' "$STICK"
