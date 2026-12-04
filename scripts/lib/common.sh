# shellcheck shell=bash
# Shared by mirror-sync.sh, canary.sh, bump-upstream.sh, bump-consumers.sh and
# release.sh. Source it; do not run it.

# Fail at once instead of prompting for credentials.
export GIT_TERMINAL_PROMPT=0

RBX_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

: "${RBX_UPSTREAM_URL:=https://github.com/chrisle/rbxport.git}"
: "${RBX_MIRROR_URL:=ssh://git@github.com/deviationist/rbxport-mirror.git}"
: "${RBX_CACHE_DIR:=${XDG_CACHE_HOME:-$HOME/.cache}/rbx-sdk}"
: "${RBX_STATE_DIR:=${XDG_STATE_HOME:-$HOME/.local/state}/rbx-sdk}"
: "${RBX_SENDMAIL:=/usr/sbin/sendmail}"
: "${RBX_CANARY_KEEP_TARGETS:=2}"
: "${RBX_CANARY_MAX_TARGET_GB:=15}"
: "${RBX_GOLDEN_DIR:=$RBX_ROOT/golden/local}"
: "${RBX_SDK_URL:=ssh://git@github.com/deviationist/rbx-sdk.git}"
: "${RBX_GH:=gh}"
: "${RBX_CONSUMERS_FILE:=$RBX_ROOT/consumers.txt}"
: "${RBX_MIN_FREE_GB:=20}"
export RBX_UPSTREAM_URL RBX_MIRROR_URL RBX_CACHE_DIR RBX_STATE_DIR RBX_SENDMAIL \
  RBX_CANARY_KEEP_TARGETS RBX_CANARY_MAX_TARGET_GB RBX_GOLDEN_DIR RBX_SDK_URL RBX_GH RBX_CONSUMERS_FILE \
  RBX_MIN_FREE_GB

SCRIPT_NAME="$(basename "$0")"

log() { printf '%s [%s] %s\n' "$(date -u +%FT%TZ)" "$SCRIPT_NAME" "$*" >&2; }

# die <exit code> <message>
die() {
  local code=$1
  shift
  log "ERROR: $*"
  exit "$code"
}

# With RBX_TEST=1 nothing may leave the test's temp root: only file:// repos
# (the SDK's own and every registry URL under $RBX_TEST_ROOT/github.com/), and
# sendmail and gh commands inside RBX_TEST_ROOT.
test_guard() {
  [ "${RBX_TEST:-}" = 1 ] || return 0
  local v url line
  for v in RBX_UPSTREAM_URL RBX_MIRROR_URL RBX_SDK_URL; do
    case ${!v} in
      file://*) ;;
      *) die 30 "test guard: $v must be a file:// URL (got '${!v}')" ;;
    esac
  done
  [ -n "${RBX_TEST_ROOT:-}" ] || die 30 "test guard: RBX_TEST_ROOT is not set"
  case ${RBX_SENDMAIL%% *} in
    */../*) die 30 "test guard: RBX_SENDMAIL must not contain /../ (got '$RBX_SENDMAIL')" ;;
    "$RBX_TEST_ROOT"/*) ;;
    *) die 30 "test guard: RBX_SENDMAIL must be inside $RBX_TEST_ROOT (got '$RBX_SENDMAIL')" ;;
  esac
  case ${RBX_GH%% *} in
    */../*) die 30 "test guard: RBX_GH must not contain /../ (got '$RBX_GH')" ;;
    "$RBX_TEST_ROOT"/*) ;;
    *) die 30 "test guard: RBX_GH must be inside $RBX_TEST_ROOT (got '$RBX_GH')" ;;
  esac
  if [ -f "$RBX_CONSUMERS_FILE" ]; then
    while read -r line || [ -n "$line" ]; do
      case $line in '' | '#'*) continue ;; esac
      read -r _ _ url _ <<<"$line"
      case $url in
        "file://$RBX_TEST_ROOT/github.com/"*) ;;
        *) die 30 "test guard: a registry URL must be file://$RBX_TEST_ROOT/github.com/<owner>/<repo>.git (got '$url')" ;;
      esac
    done <"$RBX_CONSUMERS_FILE"
  fi
}
test_guard

# One lock for all three scripts. A script started by another (canary runs
# mirror-sync) inherits RBX_LOCK_HELD and does not lock again.
acquire_lock() {
  [ -z "${RBX_LOCK_HELD:-}" ] || return 0
  mkdir -p "$RBX_CACHE_DIR"
  exec 9>"$RBX_CACHE_DIR/lock"
  if ! flock -n 9; then
    log "another run holds the lock; waiting"
    flock 9
  fi
  export RBX_LOCK_HELD=1
}

# notify <subject>; the body is read from stdin.
notify() {
  local subject=$1 body
  body=$(cat)
  if [ -z "${RBX_MAILTO:-}" ]; then
    printf 'Subject: %s\n\n%s\n' "$subject" "$body"
    return 0
  fi
  # shellcheck disable=SC2086  # RBX_SENDMAIL may carry arguments
  if ! printf 'To: %s\nSubject: %s\n\n%s\n' "$RBX_MAILTO" "$subject" "$body" |
    $RBX_SENDMAIL -t -i; then
    log "sending mail failed (subject: $subject)"
    return 1
  fi
}

# pin_rewrite <tree> <upstream-git-dir> tag|rev <value>
# The one place the upstream pin is rewritten. Sets every rbl-* dependency in
# <tree>/Cargo.toml, UPSTREAM_TAG in version.rs, and rust-toolchain.toml from
# upstream at <value>. Everything is built and checked in a staging directory
# first; the tree is written only when all of it is valid.
pin_rewrite() {
  local stage rc=0
  stage=$(mktemp -d) || return 1
  _pin_rewrite "$stage" "$@" || rc=$?
  rm -rf "$stage"
  return "$rc"
}

_pin_rewrite() {
  local stage=$1 tree=$2 gitdir=$3 kind=$4 value=$5
  case $kind in
    tag | rev) ;;
    *)
      log "pin_rewrite: kind must be tag or rev"
      return 1
      ;;
  esac
  if ! [[ $value =~ ^[A-Za-z0-9._+-]+$ ]]; then
    log "pin_rewrite: odd value '$value'"
    return 1
  fi
  local manifest=$tree/Cargo.toml version=$tree/crates/rbx-sdk/src/version.rs
  local want got
  want=$(grep -cE '^rbl-[a-z0-9-]+ *=.*git *=' "$manifest" || true)
  if [ "$want" -eq 0 ]; then
    log "pin_rewrite: no rbl-* git dependency in $manifest"
    return 1
  fi
  if ! git -C "$gitdir" show "$value:rust-toolchain.toml" >"$stage/toolchain" 2>/dev/null; then
    log "pin_rewrite: upstream has no rust-toolchain.toml at $value"
    return 1
  fi
  sed -E "/^rbl-[a-z0-9-]+ *=.*git *=/ s/([ ,{])(tag|rev) = \"[^\"]*\"/\1$kind = \"$value\"/" \
    "$manifest" >"$stage/manifest"
  got=$(grep -cE "^rbl-[a-z0-9-]+ *=.*git *=.*[ ,{]$kind = \"$value\"" "$stage/manifest" || true)
  if [ "$got" -ne "$want" ]; then
    log "pin_rewrite: rewrote $got of $want rbl-* lines"
    return 1
  fi
  sed -E "s/^(pub const UPSTREAM_TAG: &str = )\"[^\"]*\";/\1\"$value\";/" "$version" >"$stage/version"
  if ! grep -q "^pub const UPSTREAM_TAG: &str = \"$value\";" "$stage/version"; then
    log "pin_rewrite: UPSTREAM_TAG not found in $version"
    return 1
  fi
  # All valid: write.
  cat "$stage/manifest" >"$manifest"
  cat "$stage/version" >"$version"
  cat "$stage/toolchain" >"$tree/rust-toolchain.toml"
}

# pin_of <tree>: prints "<tag|rev> <value>" of the first rbl-* pin.
pin_of() {
  grep -m1 -E '^rbl-[a-z0-9-]+ *=.*git *=' "$1/Cargo.toml" |
    sed -nE 's/.*[ ,{](tag|rev) = "([^"]*)".*/\1 \2/p'
}

# channel_of <tree>: the toolchain channel in <tree>/rust-toolchain.toml.
channel_of() {
  sed -nE 's/^channel *= *"([^"]*)".*/\1/p' "$1/rust-toolchain.toml" | head -n1
}

# The bare upstream clone (mirror-sync fills it).
upstream_dir() { printf '%s/upstream.git' "$RBX_CACHE_DIR"; }
