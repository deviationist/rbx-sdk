#!/usr/bin/env bash
# Keep the mirror identical to upstream: main and dev (forced, they are
# upstream's branches) and every tag (never forced). Creates no commits and
# touches no other ref. A moved tag stops the sync: exit 30, and mail.
set -euo pipefail
# shellcheck source=lib/common.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"

acquire_lock
UP=$(upstream_dir)

# Any sync failure: log, mail, exit 30 (like the moved-tag anomaly).
sync_fail() {
  log "sync failed: $*"
  printf 'The mirror sync failed and pushed nothing more.\n\n%s\n' "$*" |
    notify "rbx-sdk: mirror sync failed" || true
  exit 30
}

[ -d "$UP" ] || git init -q --bare "$UP" || sync_fail "cannot create $UP"

# "<name> <object>" per tag of <url>, peeled lines dropped.
ls_tags() {
  git ls-remote --tags "$1" 'refs/tags/*' |
    awk '$2 !~ /\^\{\}$/ { sub("refs/tags/", "", $2); print $2, $1 }' | sort
}
ls_head() { git ls-remote --heads "$1" "refs/heads/$2" | awk '{print $1}'; }

up_tags=$(ls_tags "$RBX_UPSTREAM_URL") || sync_fail "cannot list upstream tags"
mirror_tags=$(ls_tags "$RBX_MIRROR_URL") || sync_fail "cannot list mirror tags"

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
    notify "rbx-sdk: mirror sync stopped, tag moved or differs" || true
  exit 30
fi

# 2. Fetch (tags are never forced).
main_obj=$(ls_head "$RBX_UPSTREAM_URL" main) || sync_fail "cannot list upstream branches"
[ -n "$main_obj" ] || sync_fail "upstream has no main branch"
dev_obj=$(ls_head "$RBX_UPSTREAM_URL" dev) || sync_fail "cannot list upstream branches"
fetch() { git -C "$UP" fetch -q --no-tags "$RBX_UPSTREAM_URL" "$1" || sync_fail "fetch of $1 failed"; }
fetch '+refs/heads/main:refs/heads/main'
have_dev=0
if [ -n "$dev_obj" ]; then
  fetch '+refs/heads/dev:refs/heads/dev'
  have_dev=1
else
  log "upstream has no dev branch"
fi
fetch 'refs/tags/*:refs/tags/*'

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
git -C "$UP" push -q --atomic "$RBX_MIRROR_URL" "${refspecs[@]}" || sync_fail "push to the mirror failed"
log "mirror in sync (new tags pushed: $new)"
