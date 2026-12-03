#!/usr/bin/env bash
# Keep the mirror identical to upstream: main and dev (forced, they are
# upstream's branches) and every tag (never forced). Creates no commits and
# touches no other ref. A moved tag stops the sync: exit 30, and mail.
set -euo pipefail
# shellcheck source=lib/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"

acquire_lock
UP=$(upstream_dir)
[ -d "$UP" ] || git init -q --bare "$UP"

# "<name> <object>" per tag of <url>, peeled lines dropped.
ls_tags() {
  git ls-remote --tags "$1" 'refs/tags/*' |
    awk '$2 !~ /\^\{\}$/ { sub("refs/tags/", "", $2); print $2, $1 }' | sort
}
ls_head() { git ls-remote --heads "$1" "refs/heads/$2" | awk '{print $1}'; }

up_tags=$(ls_tags "$RBX_UPSTREAM_URL")
mirror_tags=$(ls_tags "$RBX_MIRROR_URL")

# 1. Anomalies: an upstream tag that differs from our cache or from the mirror.
problems=""
while read -r name obj; do
  [ -n "$name" ] || continue
  cached=$(git -C "$UP" rev-parse -q --verify "refs/tags/$name" 2>/dev/null || true)
  if [ -n "$cached" ] && [ "$cached" != "$obj" ]; then
    problems+="tag $name moved upstream: was $cached, now $obj"$'\n'
  fi
  m=$(awk -v n="$name" '$1 == n {print $2}' <<<"$mirror_tags")
  if [ -n "$m" ] && [ "$m" != "$obj" ]; then
    problems+="tag $name differs: mirror $m, upstream $obj"$'\n'
  fi
done <<<"$up_tags"
if [ -n "$problems" ]; then
  log "sync stopped: $problems"
  printf 'The mirror sync stopped. Upstream promises immutable tags, so this is an anomaly.\nThe mirror keeps its tag; nothing was pushed.\n\n%s\nCheck upstream before doing anything else.\n' "$problems" |
    notify "rbx-sdk: mirror sync stopped, tag moved or differs"
  exit 30
fi

# 2. Fetch (tags are never forced).
[ -n "$(ls_head "$RBX_UPSTREAM_URL" main)" ] || die 30 "upstream has no main branch"
git -C "$UP" fetch -q --no-tags "$RBX_UPSTREAM_URL" '+refs/heads/main:refs/heads/main'
have_dev=0
if [ -n "$(ls_head "$RBX_UPSTREAM_URL" dev)" ]; then
  git -C "$UP" fetch -q --no-tags "$RBX_UPSTREAM_URL" '+refs/heads/dev:refs/heads/dev'
  have_dev=1
else
  log "upstream has no dev branch"
fi
git -C "$UP" fetch -q --no-tags "$RBX_UPSTREAM_URL" 'refs/tags/*:refs/tags/*'

# 3. Push exactly main, dev and the tags the mirror lacks.
refspecs=('+refs/heads/main:refs/heads/main')
[ "$have_dev" -eq 0 ] || refspecs+=('+refs/heads/dev:refs/heads/dev')
new=0
while read -r name _; do
  [ -n "$name" ] || continue
  if ! awk -v n="$name" '$1 == n {f=1} END {exit !f}' <<<"$mirror_tags"; then
    refspecs+=("refs/tags/$name:refs/tags/$name")
    new=$((new + 1))
  fi
done <<<"$up_tags"
git -C "$UP" push -q "$RBX_MIRROR_URL" "${refspecs[@]}"
log "mirror in sync (new tags pushed: $new)"
