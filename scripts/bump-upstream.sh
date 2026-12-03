#!/usr/bin/env bash
# Move the upstream pin to a new tag on a branch.
#   bump-upstream.sh <tag> [--accept-changes]
# Exit: 0 done (committed on chore/upstream-<tag>, never pushed), 10 golden
# results CHANGED (branch left for inspection; --accept-changes writes new
# baselines), 30 configuration, 2 usage.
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
    *) [ -z "$TAG" ] || die 2 "one tag only"; TAG=$a ;;
  esac
done
[ -n "$TAG" ] || die 2 "usage: bump-upstream.sh <tag> [--accept-changes]"

acquire_lock
cd "$RBX_ROOT"
[ -z "$(git status --porcelain)" ] || die 30 "the working tree is not clean; commit or stash first"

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
git rev-parse -q --verify "refs/heads/$BRANCH" >/dev/null && die 30 "branch $BRANCH already exists"
git checkout -q -b "$BRANCH"

pin_rewrite "$RBX_ROOT" "$UP" tag "$TAG" || die 30 "pin rewrite failed"
cargo update -p rbl-analysis
make check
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

if [ "$changed" -eq 1 ]; then
  if [ "$ACCEPT" -eq 0 ]; then
    log "results CHANGED against $OLD_PIN; branch $BRANCH left uncommitted for inspection (rerun with --accept-changes to take them)"
    exit 10
  fi
  golden baseline --force
elif [ -f "$RBX_GOLDEN_DIR/corpus.json" ]; then
  golden baseline --force
fi

git add Cargo.toml Cargo.lock rust-toolchain.toml crates/rbx-sdk/src/version.rs
git commit -q -m "chore(deps): bump upstream to $TAG"
log "committed on $BRANCH; not pushed"
