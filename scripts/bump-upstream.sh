#!/usr/bin/env bash
# Move the upstream pin to a new tag on a branch.
#   bump-upstream.sh <tag> [--accept-changes]
# Exit: 0 done (committed on chore/upstream-<tag>, never pushed), 10 golden
# results CHANGED (branch left for inspection; --accept-changes writes new
# baselines), 30 configuration or failure, 2 usage. On any failure the branch
# is deleted and the original branch is checked out again.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/common.sh
. "$SCRIPT_DIR/lib/common.sh"

TAG=""
ACCEPT=0
for a in "$@"; do
  case $a in
    --accept-changes) ACCEPT=1 ;;
    -*) die 2 "usage: bump-upstream.sh <tag> [--accept-changes]" ;;
    *)
      [ -z "$TAG" ] || die 2 "one tag only"
      TAG=$a
      ;;
  esac
done
[ -n "$TAG" ] || die 2 "usage: bump-upstream.sh <tag> [--accept-changes]"

acquire_lock
cd "$RBX_ROOT"
# A `git status` that fails says nothing about the tree: refuse that too.
status_err=$(mktemp) || die 30 "cannot create a temp file for git status's errors"
# Removed on every exit until `trap undo EXIT` (below) replaces this.
trap 'rm -f "$status_err"' EXIT
if ! dirty=$(git status --porcelain 2>"$status_err"); then
  err=$(head -n1 "$status_err")
  die 30 "cannot check that the working tree is clean: git status failed in $RBX_ROOT${err:+ ($err)}"
fi
rm -f "$status_err"
[ -z "$dirty" ] || die 30 "the working tree is not clean; commit or stash first"

# The mirror must hold the tag at the same object as upstream (sync first).
"$SCRIPT_DIR/mirror-sync.sh"
UP=$(upstream_dir)
obj() { git ls-remote "$1" "refs/tags/$TAG" | awk '{print $1}'; }
up_obj=$(obj "$RBX_UPSTREAM_URL")
mirror_obj=$(obj "$RBX_MIRROR_URL")
[ -n "$up_obj" ] || die 30 "upstream has no tag $TAG"
[ "$up_obj" = "$mirror_obj" ] || die 30 "the mirror's $TAG ($mirror_obj) differs from upstream's ($up_obj)"

read -r _ OLD_PIN < <(pin_of "$RBX_ROOT")
BRANCH=chore/upstream-$TAG
if git rev-parse -q --verify "refs/heads/$BRANCH" >/dev/null; then
  die 30 "branch $BRANCH already exists"
fi
ORIG=$(git symbolic-ref -q --short HEAD || git rev-parse HEAD)

# Undo on any failure: back to the original branch, new branch deleted.
KEEP=0
DONE=0
# shellcheck disable=SC2329  # called through the EXIT trap
undo() {
  local rc=$?
  trap - EXIT
  if [ "$DONE" -eq 1 ] || [ "$KEEP" -eq 1 ]; then exit "$rc"; fi
  log "failed (exit $rc): returning to $ORIG and deleting $BRANCH"
  git reset -q --hard || true
  git checkout -q "$ORIG" || log "could not check out $ORIG; recover with: git checkout $ORIG && git branch -D $BRANCH"
  git branch -q -D "$BRANCH" || true
  exit "$rc"
}
trap undo EXIT
trap 'exit 143' TERM INT HUP

git checkout -q -b "$BRANCH"
pin_rewrite "$RBX_ROOT" "$UP" tag "$TAG" || die 30 "pin rewrite failed"
cargo update -p rbl-analysis
# make check must not inherit this script's RBX_* state (the lock marker would
# break the script tests).
unset_args=()
for v in $(compgen -v RBX_); do unset_args+=(-u "$v"); done
env "${unset_args[@]}" make check
cargo build --locked -p rbx-golden --features reference

golden() { cargo run --locked -q -p rbx-golden -- "$@"; }
changed=0
if [ -f "$RBX_GOLDEN_DIR/corpus.json" ]; then
  r=0
  golden compare --baseline "$OLD_PIN" || r=$?
  case $r in
    0) ;;
    10) changed=1 ;;
    30) die 30 "golden compare: configuration error" ;;
    *) die 30 "golden compare crashed (exit $r)" ;;
  esac
else
  log "no corpus in $RBX_GOLDEN_DIR: golden compare skipped"
fi

if [ "$changed" -eq 1 ] && [ "$ACCEPT" -eq 0 ]; then
  KEEP=1
  log "results CHANGED against $OLD_PIN; branch $BRANCH left uncommitted for inspection (rerun with --accept-changes to take them; to give up: git reset --hard && git checkout $ORIG && git branch -D $BRANCH)"
  exit 10
fi
if [ -f "$RBX_GOLDEN_DIR/corpus.json" ]; then
  golden baseline --force
fi

git add Cargo.toml Cargo.lock rust-toolchain.toml crates/rbx-sdk/src/version.rs
git commit -q -m "chore(deps): bump upstream to $TAG"
DONE=1
log "committed on $BRANCH; not pushed"
log "next: push the branch and open the PR; after it merges, the version PR and then make release-tag (docs/releasing.md)"
