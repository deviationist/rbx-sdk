# shellcheck shell=bash
# The sandbox every test-copy script runs in. Source it; do not run it.
# The rules are docs/library-edits.md (*Test copies*) and the plan
# docs/plans/add-track.md (*Scripts*).
#
# A script parses and validates its arguments, then calls `tc_sandbox "$@"`.
# Outside the sandbox that checks setpriv and Landlock, the test-copy root and
# the protected list, and re-runs the script under `env -i` and a Landlock
# write allow-list of the root (and /dev/null); it never returns. Inside, it
# checks that a write outside the root is denied, and returns.
#
# Exit codes: 0 done, 1 a check failed, 2 usage, 30 the sandbox or its
# configuration (fail closed).

TC_LIB="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
# shellcheck disable=SC2034 # used by the scripts that source this
TC_REPO="$(cd "$TC_LIB/../../.." && pwd -P)"
TC_SCRIPT="$(cd "$(dirname "$0")" && pwd -P)/$(basename "$0")"
TC_NAME="$(basename "$0")"
TC_PY="$TC_LIB/tc.py"
# Variables a script passes into the sandbox besides the fixed ones.
TC_PASS=()
# What this run made, oldest first: "f:<path>" or "d:<path>".
TC_MADE=()
# Set to 1 once a script's work is complete: nothing is removed on exit.
TC_DONE=0
# Files removed whenever the script exits, however it exits (tc_drop_on_exit).
TC_DROP=()
# Processes a script started in the background, stopped whenever it exits
# (tc_stop_on_exit).
TC_STOP=()

# Every write right setpriv's Landlock knows.
TC_RIGHTS=write-file,remove-file,remove-dir,make-reg,make-dir,make-sym,make-char,make-block,make-sock,make-fifo,refer,truncate

tc_log() { printf '%s [%s] %s\n' "$(date -u +%FT%TZ)" "$TC_NAME" "$*" >&2; }

# tc_die <exit code> <message>
tc_die() {
  local code=$1
  shift
  tc_log "ERROR: $*"
  exit "$code"
}

# tc_name <what> <value>: a name or label: [A-Za-z0-9._-]+, not . or ..
tc_name() {
  if ! [[ $2 =~ ^[A-Za-z0-9._-]+$ ]] || [ "$2" = . ] || [ "$2" = .. ]; then
    tc_die 2 "$1 '$2' must match [A-Za-z0-9._-]+ and not be . or .."
  fi
}

# tc_value <flag> <remaining argument count>: a flag must have its value.
tc_value() { [ "$2" -ge 2 ] || tc_die 2 "$1 needs a value"; }

# tc_tool_path <path>: an executable regular file; prints its canonical path.
tc_tool_path() {
  local t
  t=$(realpath -e -- "$1" 2>/dev/null) || tc_die 2 "--tool $1 does not exist"
  { [ -f "$t" ] && [ -x "$t" ]; } || tc_die 2 "--tool $1 is not an executable file"
  printf '%s\n' "$t"
}

# tc_readable_file <flag> <path>: a readable regular file; prints its canonical path.
tc_readable_file() {
  local f
  f=$(realpath -e -- "$2" 2>/dev/null) || tc_die 2 "$1 $2 does not exist"
  { [ -f "$f" ] && [ -r "$f" ]; } || tc_die 2 "$1 $2 is not a readable file"
  printf '%s\n' "$f"
}

_tc_id() { stat -L -c '%d:%i' -- "$1"; }

# _tc_within <path> <folder>: true when <path> or one of its parents is
# <folder>, by (device, inode). <path> is canonical; missing parts are skipped.
_tc_within() {
  local d=$1 want
  want=$(_tc_id "$2") || return 1
  while :; do
    if [ -e "$d" ] && [ "$(_tc_id "$d")" = "$want" ]; then return 0; fi
    [ "$d" != / ] || return 1
    d=$(dirname -- "$d")
  done
}

# ---- outside the sandbox ----------------------------------------------------

_tc_outside() {
  local setpriv root state entry canon list="" parent run rc
  setpriv=$(command -v setpriv) || tc_die 30 "setpriv is not installed (util-linux 2.40 or later, with Landlock)"
  local help
  help=$("$setpriv" --help 2>&1 || true)
  grep -q -- '--landlock-access' <<<"$help" ||
    tc_die 30 "this setpriv has no --landlock-access (util-linux 2.40 or later is needed)"

  if [ -n "${RBX_TESTCOPY_DIR:-}" ]; then
    root=$RBX_TESTCOPY_DIR
  else
    # RBX_STATE_DIR's own default, as scripts/lib/common.sh sets it.
    state=${RBX_STATE_DIR:-${XDG_STATE_HOME:-${HOME:?HOME is not set}/.local/state}/rbx-sdk}
    root=$state/testcopy
  fi
  [ -d "$root" ] || tc_die 30 "the test-copy root $root does not exist (make it once: mkdir -m 700 -p $root)"
  root=$(realpath -e -- "$root") || tc_die 30 "cannot resolve the test-copy root"
  [ "$root" != / ] || tc_die 30 "the test-copy root cannot be /"

  [ -n "${RBX_TESTCOPY_PROTECTED+set}" ] || tc_die 30 "RBX_TESTCOPY_PROTECTED is not set (the folders never to write: the live library's folder, its share folder, the music folders)"
  [ -n "$RBX_TESTCOPY_PROTECTED" ] || tc_die 30 "RBX_TESTCOPY_PROTECTED is empty"
  case $RBX_TESTCOPY_PROTECTED in *$'\n'*) tc_die 30 "RBX_TESTCOPY_PROTECTED holds a newline" ;; esac
  local -a entries
  IFS=: read -r -a entries <<<"$RBX_TESTCOPY_PROTECTED"
  case $RBX_TESTCOPY_PROTECTED in :* | *: | *::*) tc_die 30 "RBX_TESTCOPY_PROTECTED has an empty entry" ;; esac
  for entry in "${entries[@]}"; do
    case $entry in /*) ;; *) tc_die 30 "RBX_TESTCOPY_PROTECTED: '$entry' is not absolute" ;; esac
    canon=$(realpath -e -- "$entry" 2>/dev/null) || tc_die 30 "RBX_TESTCOPY_PROTECTED: '$entry' does not exist"
    if _tc_within "$root" "$canon"; then tc_die 30 "the test-copy root $root is inside the protected $canon"; fi
    if _tc_within "$canon" "$root"; then tc_die 30 "the protected $canon is inside the test-copy root $root"; fi
    list=${list:+$list:}$canon
  done

  # The self-test inside writes beside the root; that proves something only
  # when this user could write there without the sandbox.
  parent=$(dirname -- "$root")
  [ -w "$parent" ] || tc_die 30 "the root's parent folder $parent is not writable by this user, so the sandbox self-test could not prove a write outside the root is denied"

  "$setpriv" --landlock-access "fs:$TC_RIGHTS" --landlock-rule "path-beneath:write-file:/dev/null" -- true 2>/dev/null ||
    tc_die 30 "Landlock is not available (the kernel lacks it, or it is turned off)"

  if [ ! -d "$root/tmp" ]; then mkdir -m 700 -- "$root/tmp" || tc_die 30 "cannot make $root/tmp"; fi
  run=$(mktemp -d "$root/tmp/run.XXXXXX") || tc_die 30 "cannot make a run folder under $root/tmp"
  mkdir -m 700 -- "$run/tmp" "$run/config" || tc_die 30 "cannot make $run/tmp"

  local -a pass=()
  local v
  for v in "${TC_PASS[@]}"; do
    if [ -n "${!v+set}" ]; then pass+=("$v=${!v}"); fi
  done
  trap 'rm -rf -- "$run"; exit 143' TERM INT HUP
  rc=0
  env -i PATH="$PATH" LANG=C.UTF-8 TMPDIR="$run/tmp" XDG_CONFIG_HOME="$run/config" \
    RBX_TESTCOPY_DIR="$root" RBX_TESTCOPY_PROTECTED="$list" RBX_TESTCOPY_SANDBOXED=1 \
    "${pass[@]}" \
    "$setpriv" --landlock-access "fs:$TC_RIGHTS" \
    --landlock-rule "path-beneath:$TC_RIGHTS:$root" \
    --landlock-rule "path-beneath:write-file:/dev/null" \
    -- bash "$TC_SCRIPT" "$@" || rc=$?
  rm -rf -- "$run"
  exit "$rc"
}

# ---- inside the sandbox ------------------------------------------------------

_tc_inside() {
  local probe parent entry tmp
  # The flag alone proves nothing (anyone can set it): everything the outside
  # set up is checked again, and Landlock must be in force.
  TC_ROOT=${RBX_TESTCOPY_DIR:-}
  { [ -n "$TC_ROOT" ] && [ -d "$TC_ROOT" ] && [ "$(realpath -e -- "$TC_ROOT")" = "$TC_ROOT" ]; } ||
    tc_die 30 "inside the sandbox without a canonical RBX_TESTCOPY_DIR"
  [ "$TC_ROOT" != / ] || tc_die 30 "the test-copy root cannot be /"
  case ${RBX_TESTCOPY_PROTECTED:-} in
    '') tc_die 30 "inside the sandbox without a protected list" ;;
    *$'\n'*) tc_die 30 "RBX_TESTCOPY_PROTECTED holds a newline" ;;
    :* | *: | *::*) tc_die 30 "RBX_TESTCOPY_PROTECTED has an empty entry" ;;
  esac
  IFS=: read -r -a TC_PROTECTED <<<"$RBX_TESTCOPY_PROTECTED"
  for entry in "${TC_PROTECTED[@]}"; do
    case $entry in /*) ;; *) tc_die 30 "RBX_TESTCOPY_PROTECTED: '$entry' is not absolute" ;; esac
    [ "$(realpath -e -- "$entry" 2>/dev/null)" = "$entry" ] ||
      tc_die 30 "RBX_TESTCOPY_PROTECTED: '$entry' is missing or not canonical"
  done
  # The run's own temp folder, as the outside made it.
  tmp=$(realpath -e -- "${TMPDIR:-/nonexistent}" 2>/dev/null) || tmp=""
  if [ -z "$tmp" ] || [ "$tmp" != "${TMPDIR:-}" ] || ! [[ $tmp == "$TC_ROOT"/tmp/run.*/tmp ]] ||
    [[ ${tmp#"$TC_ROOT"/tmp/run.} == */*/* ]]; then
    tc_die 30 "TMPDIR is not this run's temp folder under $TC_ROOT/tmp"
  fi
  # setpriv sets no_new_privs before it applies Landlock.
  grep -qE '^NoNewPrivs:[[:space:]]+1$' /proc/self/status ||
    tc_die 30 "no_new_privs is not set: this is not the sandbox setpriv made"
  # access(2) is not mediated by Landlock, so this sees the user's own
  # rights: the parent must be writable for the self-test to prove anything.
  parent=$(dirname -- "$TC_ROOT")
  [ -w "$parent" ] || tc_die 30 "the root's parent folder $parent is not writable by this user, so the sandbox self-test could not prove a write outside the root is denied"
  umask 077

  # The self-test: a write inside the root works, one beside it is denied.
  probe="$TMPDIR/.rbx-testcopy-probe"
  { : >"$probe" && rm -f -- "$probe"; } 2>/dev/null ||
    tc_die 30 "sandbox self-test: cannot write inside the root ($TMPDIR)"
  probe="$parent/.rbx-testcopy-probe.$$.$RANDOM"
  if (: >"$probe") 2>/dev/null; then
    rm -f -- "$probe"
    tc_die 30 "sandbox self-test: a write outside $TC_ROOT ($probe) was allowed; Landlock is not in force"
  fi
  if mkdir -- "$probe" 2>/dev/null; then
    rmdir -- "$probe"
    tc_die 30 "sandbox self-test: a folder outside $TC_ROOT ($probe) could be made; Landlock is not in force"
  fi
  tc_log "sandbox: writes are allowed under $TC_ROOT only; a write to $parent was denied (self-test passed)"
  trap _tc_on_exit EXIT
}

# tc_sandbox "$@": see the header.
tc_sandbox() {
  if [ "${RBX_TESTCOPY_SANDBOXED:-}" = 1 ]; then
    _tc_inside
  else
    _tc_outside "$@"
  fi
}

# ---- paths and what a run makes -------------------------------------------------

# tc_inside_root <path>: prints the canonical path when it is under the root
# (a walk up its parents comparing device and inode with the root's; a
# symlink out of the root resolves outside and fails) and in no protected
# folder; otherwise exits 1.
tc_inside_root() {
  local c p
  c=$(realpath -m -- "$1") || tc_die 1 "cannot resolve $1"
  _tc_within "$c" "$TC_ROOT" || tc_die 1 "$1 is outside the test-copy root $TC_ROOT"
  for p in "${TC_PROTECTED[@]}"; do
    if _tc_within "$c" "$p"; then tc_die 1 "$1 is inside the protected $p"; fi
  done
  printf '%s\n' "$c"
}

# tc_exact <path>: tc_inside_root, and the canonical path must be the path
# as given, so no symlink on the way leads elsewhere (a returned/ that is a
# link to another library, a library/ that is a link); prints it.
tc_exact() {
  local c
  c=$(tc_inside_root "$1") || exit
  [ "$c" = "$1" ] || tc_die 1 "$1 is reached through a symlink (it resolves to $c)"
  printf '%s\n' "$c"
}

# tc_not_protected <path>: exits 1 when the canonical path is in a protected folder.
tc_not_protected() {
  local c p
  c=$(realpath -m -- "$1") || tc_die 1 "cannot resolve $1"
  for p in "${TC_PROTECTED[@]}"; do
    if _tc_within "$c" "$p"; then tc_die 1 "$1 is inside the protected $p"; fi
  done
}

# tc_mounts_under <canonical dir> [mountinfo]: prints each mount point at or
# under the folder (from /proc/self/mountinfo, octal escapes undone); true
# when there is one.
tc_mounts_under() {
  local dir=$1 info=${2:-/proc/self/mountinfo} mp found=1
  while read -r _ _ _ _ mp _; do
    mp=$(printf '%b' "$mp")
    case $mp in "$dir" | "$dir"/*)
      printf '%s\n' "$mp"
      found=0
      ;;
    esac
  done <"$info"
  return "$found"
}

# tc_mkdir <path>: makes a folder that does not exist yet (mode 0700) and
# records it, so a failed run removes it.
tc_mkdir() {
  tc_inside_root "$1" >/dev/null
  mkdir -m 700 -- "$1" || tc_die 1 "cannot make $1"
  TC_MADE+=("d:$1")
}

# tc_made <path>: records a file this run made.
tc_made() { TC_MADE+=("f:$1"); }

# tc_mkdir_tree <path>: tc_mkdir, but a failed run removes the folder whole
# (rm -rf of a folder this run made, with whatever it put there).
tc_mkdir_tree() {
  tc_inside_root "$1" >/dev/null
  mkdir -m 700 -- "$1" || tc_die 1 "cannot make $1"
  TC_MADE+=("r:$1")
}

# tc_drop_on_exit <path>: removes the file <path> when the script exits, on
# success, failure or a signal alike (bash runs the EXIT trap on TERM and
# INT), until tc_keep_on_exit. For a file a script makes for a moment, such
# as the in-use case's master.db-journal.
tc_drop_on_exit() { TC_DROP+=("$1"); }

# tc_keep_on_exit: forget the files tc_drop_on_exit named.
tc_keep_on_exit() { TC_DROP=(); }

# tc_stop_on_exit <pid>: stops (SIGTERM, then waits for) a process the
# script started in the background when the script exits, however it exits,
# until tc_stopped. For reload.sh's inotify watch.
tc_stop_on_exit() { TC_STOP+=("$1"); }

# tc_stopped: forget the processes tc_stop_on_exit named.
tc_stopped() { TC_STOP=(); }

# On any exit, stop the processes tc_stop_on_exit named and remove the files
# tc_drop_on_exit named. On a failed run, also
# remove only what it made, newest first: files with rm, folders with rmdir
# (a folder something else wrote into stays), and a tree made with
# tc_mkdir_tree whole.
_tc_on_exit() {
  local rc=$? i item
  # The drops first, and every stop tolerant of a process already gone: under
  # `set -e` a failing command would end this trap early.
  for item in "${TC_DROP[@]}"; do rm -f -- "$item" || true; done
  for item in "${TC_STOP[@]}"; do
    kill -TERM "$item" 2>/dev/null || true
    wait "$item" 2>/dev/null || true
  done
  [ "$rc" -ne 0 ] && [ "$TC_DONE" -eq 0 ] || return 0
  for ((i = ${#TC_MADE[@]} - 1; i >= 0; i--)); do
    item=${TC_MADE[$i]}
    case $item in
      f:*) rm -f -- "${item#f:}" ;;
      d:*) rmdir -- "${item#d:}" 2>/dev/null || tc_log "left ${item#d:} (not empty)" ;;
      r:*) rm -rf -- "${item#r:}" ;;
    esac
  done
}

# tc_sha <file>: its SHA-256.
tc_sha() { sha256sum -- "$1" | cut -d' ' -f1; }

# tc_one_link <base>: every file under the base has one hard link (checked
# before a chmod, so a link could never carry the mode change to another
# file). The list first, so a find that fails (an unreadable folder) stops
# the run.
tc_one_link() {
  local f n list
  list=$(mktemp "$TMPDIR/files.XXXXXX")
  find "$1" -type f -print0 >"$list" || tc_die 1 "cannot list every file of $1"
  while IFS= read -r -d '' f; do
    n=$(stat -c %h -- "$f")
    [ "$n" -eq 1 ] || tc_die 1 "$f has $n hard links: a mode change would reach another file"
  done <"$list"
  rm -f -- "$list"
}

# tc_seal_base <base> <file>...: how a base is frozen, by take-base.sh and
# make-fixture-base.sh alike: SHA256SUMS of the files named (relative to the
# base), one link per file again, then the whole base read-only (chmod -R a-w).
tc_seal_base() {
  local base=$1
  shift
  [ $# -gt 0 ] || tc_die 1 "tc_seal_base: no files named for $base/SHA256SUMS"
  tc_made "$base/SHA256SUMS"
  (cd "$base" && sha256sum -- "$@" >SHA256SUMS)
  tc_one_link "$base"
  chmod -R a-w -- "$base"
}

# tc_work_passphrase <work> <marker>: for a working copy of a fixture base
# (the marker says fixture=1; new-work.sh), prints its passphrase file,
# <work>/fixture.passphrase; for any other, nothing.
tc_work_passphrase() {
  local p
  [ "$(tc_marker_get "$2" fixture)" = 1 ] || return 0
  p=$(tc_exact "$1/fixture.passphrase") || exit
  [ -f "$p" ] || tc_die 1 "$1 is a working copy of a fixture base, but holds no fixture.passphrase"
  printf '%s\n' "$p"
}

# tc_cp <args...>: cp sharing blocks where the file system can
# (--reflink=auto), a plain cp where GNU cp lacks the flag.
tc_cp() {
  local help
  help=$(cp --help 2>/dev/null || true)
  if grep -q -- '--reflink' <<<"$help"; then
    cp --reflink=auto "$@"
  else
    cp "$@"
  fi
}

# tc_copy <from> <to>: one file copied (tc_cp), never over an existing file;
# recorded as made.
tc_copy() {
  [ ! -e "$2" ] || tc_die 1 "$2 exists; nothing is copied over a file"
  tc_cp -- "$1" "$2" || tc_die 1 "cannot copy $1"
  tc_made "$2"
}

# tc_tool <tool> <args...>: the tool with a clean environment: no RB_* or
# RBX_* variable, only PATH, LANG, TMPDIR and an empty XDG_CONFIG_HOME.
tc_tool() {
  local tool=$1
  shift
  env -i PATH="$PATH" LANG="$LANG" TMPDIR="$TMPDIR" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" "$tool" "$@"
}

# tc_tool_home <tool> <args...>: tc_tool, but HOME and XDG_CONFIG_HOME are an
# empty folder of this run's own ($TMPDIR/home, made on first use, under the
# root): the USB export copies the DJ's settings from the rekordbox settings
# folder under them, and refuses the home folder and every folder above it.
# The folder must be empty before the call and still empty after it.
tc_tool_home() {
  local tool=$1 home="$TMPDIR/home" rc=0
  shift
  [ -d "$home" ] || mkdir -m 700 -- "$home" || tc_die 1 "cannot make $home"
  tc_empty_dir "$home" || tc_die 1 "the tool's home folder $home is not empty"
  env -i PATH="$PATH" LANG="$LANG" TMPDIR="$TMPDIR" HOME="$home" XDG_CONFIG_HOME="$home/.config" \
    "$tool" "$@" || rc=$?
  tc_empty_dir "$home" || tc_die 1 "the tool wrote into its empty home folder $home"
  return "$rc"
}

# tc_empty_dir <dir>: true when the folder holds nothing. A folder that
# cannot be listed (unreadable, gone) is never taken as empty: find's exit
# status is checked, and the run stops.
tc_empty_dir() {
  local found
  found=$(find "$1" -mindepth 1 -print -quit) || tc_die 1 "cannot list $1"
  [ -z "$found" ]
}

# tc_py <command> <args...>: the JSON and audio helper (Python, standard
# library only, isolated mode, no bytecode written).
tc_py() { python3 -I -B "$TC_PY" "$@"; }

# Marker files (.rbx-work): key=value lines.
tc_marker_get() { # <file> <key>
  sed -n "s/^$2=//p" "$1" | head -n1
}

# tc_marker_count <file> <key>: a count in the marker (adds, edits,
# deletes, playlists, artworks, reloads, cues, usb_exports); a working copy
# made before the key existed has none, which is 0.
# Exits 1 on a value that is not a whole number.
tc_marker_count() {
  local v
  v=$(tc_marker_get "$1" "$2")
  v=${v:-0}
  [[ $v =~ ^[0-9]+$ ]] || tc_die 1 "$1 holds $2=$v, which is not a count; discard the working copy"
  printf '%s\n' "$v"
}

tc_marker_set() { # <file> <key> <value>: rewrites the file in place (no rename)
  local f=$1 k=$2 v=$3 body
  body=$(grep -v "^$k=" "$f"; printf '%s=%s\n' "$k" "$v")
  printf '%s\n' "$body" >"$f"
}
