#!/usr/bin/env bash
# Tag a merged version PR.
#   release.sh --tag <version>
# Finds the merged PR whose head is chore/release-<version>, checks that its
# merge commit is on the SDK's main and carries [workspace.package] version
# <version>, makes the annotated tag v<version> on it and pushes the tag only.
# Works in its own bare clone of the SDK; builds nothing. Rules and the whole
# release procedure: docs/releasing.md.
# Exit: 0 tagged (or already tagged on that commit), 30 configuration or
# infrastructure (no merged PR, a mismatch, a tag on another commit, a failed
# push), 2 usage.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/common.sh
. "$SCRIPT_DIR/lib/common.sh"
# shellcheck source=lib/remote.sh
. "$SCRIPT_DIR/lib/remote.sh"

USAGE="usage: release.sh --tag <version>   (for example 0.5.0, without the v; preparing the version PR is a follow-up, not part of this script)"

{ [ "${1:-}" = --tag ] && [ $# -eq 2 ]; } || die 2 "$USAGE"
VERSION=$2
[[ $VERSION =~ ^${_SEMVER_RE}$ ]] || die 2 "'$VERSION' is not a version like 0.5.0 (no leading v). $USAGE"
TAG=v$VERSION
BRANCH=chore/release-$VERSION

# Only the tag is pushed, and for real.
DRY_RUN=0

acquire_lock

SDK_GIT="$RBX_CACHE_DIR/sdk.git"
SLUG=$(github_slug "$RBX_SDK_URL") || die 30 "RBX_SDK_URL is not a GitHub clone URL of the accepted forms"
own_clone "$RBX_SDK_URL" "$SDK_GIT" --bare || die 30 "could not clone or update $SDK_GIT (a moved tag or a folder without the marker is a configuration error)"

# The merged version PR. One TSV line per PR: number, url, state, isDraft,
# headRefOid, mergeCommit oid, mergeable.
JSON_FIELDS='number,url,state,isDraft,headRefOid,mergeCommit,mergeable'
JQ_EXPR='.[] | [.number, .url, .state, .isDraft, .headRefOid, (.mergeCommit.oid // ""), .mergeable] | @tsv'
# shellcheck disable=SC2086  # RBX_GH may carry arguments
prs=$($RBX_GH pr list --repo "$SLUG" --head "$BRANCH" --state merged --json "$JSON_FIELDS" --jq "$JQ_EXPR") ||
  die 30 "gh pr list failed"
[ -n "$prs" ] || die 30 "no merged PR with head $BRANCH in $SLUG (open or closed ones do not count)"
[ "$(printf '%s\n' "$prs" | wc -l)" -eq 1 ] || die 30 "more than one merged PR with head $BRANCH; not guessing which one"
IFS=$'\t' read -r pr_number _ pr_state _ _ MERGE_SHA _ <<<"$prs"
[ "$pr_state" = MERGED ] || die 30 "PR #$pr_number is $pr_state, not MERGED"
[[ $MERGE_SHA =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || die 30 "PR #$pr_number has no usable merge commit ('$MERGE_SHA')"

git -C "$SDK_GIT" cat-file -e "$MERGE_SHA^{commit}" 2>/dev/null ||
  die 30 "merge commit $MERGE_SHA of PR #$pr_number is not in the SDK clone"
git -C "$SDK_GIT" merge-base --is-ancestor "$MERGE_SHA" refs/heads/main ||
  die 30 "merge commit $MERGE_SHA of PR #$pr_number is not reachable from main"

# [workspace.package] version at that commit.
at_commit=$(git -C "$SDK_GIT" show "$MERGE_SHA:Cargo.toml" 2>/dev/null |
  awk '/^\[/ { s = ($0 == "[workspace.package]") } s && /^version[ \t]*=/ { gsub(/^[^"]*"|"[^"]*$/, ""); print; exit }')
[ "$at_commit" = "$VERSION" ] ||
  die 30 "[workspace.package] version at $MERGE_SHA is '${at_commit:-none}', not $VERSION"

next_steps() {
  printf 'next: make bump-consumers TAG=%s\n' "$TAG"
  printf 'also run the nightly once by hand (docs/upstream-tracking.md, the nightly unit)\n'
}

# A tag already on the remote is never moved: same commit is done, any other is an error.
remote_tag=$(git -C "$SDK_GIT" ls-remote origin "refs/tags/$TAG" | awk '{print $1}')
if [ -n "$remote_tag" ]; then
  kind=$(git -C "$SDK_GIT" cat-file -t "refs/tags/$TAG") || die 30 "$TAG is on the remote but not in the clone (it appeared after the fetch); run again"
  [ "$kind" = tag ] || die 30 "$TAG on the remote is not an annotated tag"
  on=$(git -C "$SDK_GIT" rev-parse "refs/tags/$TAG^{commit}")
  [ "$on" = "$MERGE_SHA" ] || die 30 "$TAG is already on $on, not on the merge commit $MERGE_SHA; tags are never moved"
  log "$TAG is already on $MERGE_SHA; nothing to push"
  next_steps
  exit 0
fi

# Not on the remote. A local tag left by a failed push is reused when right.
if git -C "$SDK_GIT" rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  [ "$(git -C "$SDK_GIT" cat-file -t "refs/tags/$TAG")" = tag ] || die 30 "the local $TAG is not annotated"
  [ "$(git -C "$SDK_GIT" rev-parse "refs/tags/$TAG^{commit}")" = "$MERGE_SHA" ] ||
    die 30 "a local $TAG sits on another commit; tags are never moved"
else
  git -C "$SDK_GIT" tag -a -m "rbx-sdk $VERSION" "$TAG" "$MERGE_SHA" || die 30 "could not create $TAG"
fi
TAG_OBJ=$(git -C "$SDK_GIT" rev-parse "refs/tags/$TAG")
push_new_ref "$SDK_GIT" "$TAG_OBJ" "refs/tags/$TAG" main || die 30 "pushing $TAG failed (nothing was overwritten)"
log "tagged $TAG on $MERGE_SHA (PR #$pr_number) and pushed the tag"
next_steps
