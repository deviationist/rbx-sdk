# shellcheck shell=bash
# Cases for scripts/release.sh. Sourced by run.sh (its helpers and world).

# release_setup <version> [<commit>]: no remote tag v<version>, and a merged
# fake PR for chore/release-<version> whose merge commit is <commit> (default:
# the commit v<version> sat on in the fake SDK remote).
release_setup() {
  local v=$1 r="$T/github.com/deviationist/rbx-sdk.git" c=${2:-}
  [ -n "$c" ] || c=$(git -C "$r" rev-parse "v$v^{commit}")
  git -C "$r" tag -d "v$v" >/dev/null 2>&1 || true
  RELEASE_COMMIT=$c
  gh_pr deviationist/rbx-sdk "chore/release-$v" 31 MERGED false "$c" "$c" UNKNOWN
}

# remote_refs: every ref of the fake SDK remote with its object.
remote_refs() {
  git -C "$T/github.com/deviationist/rbx-sdk.git" for-each-ref --format='%(objectname) %(refname)'
}

release() { run "$T/sdk/scripts/release.sh" "$@"; }

case_release_tags_the_merge_commit() {
  local r="$T/github.com/deviationist/rbx-sdk.git" heads_before co_head co_refs
  release_setup 0.5.0
  heads_before=$(git -C "$r" for-each-ref --format='%(objectname) %(refname)' refs/heads)
  co_head=$(git -C "$T/sdk" rev-parse HEAD)
  co_refs=$(git -C "$T/sdk" for-each-ref)
  release --tag 0.5.0
  eq "$RC" 0 "release exit: $OUT"
  eq "$(git -C "$r" cat-file -t refs/tags/v0.5.0)" tag "the remote tag is annotated"
  eq "$(git -C "$r" rev-parse 'refs/tags/v0.5.0^{commit}')" "$RELEASE_COMMIT" "the tag is on the merge commit"
  eq "$(git -C "$r" tag -l --format='%(contents:subject)' v0.5.0)" "rbx-sdk 0.5.0" "the tag message"
  eq "$(git -C "$r" for-each-ref --format='%(objectname) %(refname)' refs/heads)" "$heads_before" "no branch pushed"
  has "$OUT" "make bump-consumers TAG=v0.5.0" "the next command is printed"
  hasnt "$OUT" "nightly" "no by-hand nightly reminder (the timer checks a new tag)"
  hasnt "$(cat "$T/ctl/calls.log")" "bump-consumers" "the bump is printed, not run"
  eq "$(git -C "$T/sdk" rev-parse HEAD)" "$co_head" "the operator's checkout keeps its HEAD"
  eq "$(git -C "$T/sdk" status --porcelain)" "" "the operator's checkout is clean"
  eq "$(git -C "$T/sdk" for-each-ref)" "$co_refs" "the operator's checkout keeps its refs"
  if [ -e "$T/sdk/.git/rbx-sdk-own-clone" ]; then fail "the operator's checkout was marked"; else pass; fi
  # again: the tag is on that commit, nothing is pushed
  local before
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 0 "second run exit: $OUT"
  eq "$(remote_refs)" "$before" "the second run changes nothing on the remote"
  has "$OUT" "make bump-consumers TAG=v0.5.0" "the next command is printed again"
}

case_release_reuses_a_local_tag_after_a_failed_push() {
  local r="$T/github.com/deviationist/rbx-sdk.git" c
  release_setup 0.5.0
  c=$RELEASE_COMMIT
  # a bare clone that already holds the tag locally, unpushed
  own_clone_for_test() { run bash -c ". '$T/sdk/scripts/lib/common.sh'; . '$T/sdk/scripts/lib/remote.sh'; own_clone 'file://$r' '$T/cache/sdk.git' --bare"; }
  own_clone_for_test
  eq "$RC" 0 "the clone is made: $OUT"
  git -C "$T/cache/sdk.git" tag -a -m "rbx-sdk 0.5.0" v0.5.0 "$c"
  release --tag 0.5.0
  eq "$RC" 0 "release exit: $OUT"
  eq "$(git -C "$r" rev-parse 'refs/tags/v0.5.0^{commit}')" "$c" "the tag reached the remote"
}

case_release_tag_on_another_commit() {
  local r="$T/github.com/deviationist/rbx-sdk.git" other before
  release_setup 0.5.0
  other=$(git -C "$r" rev-parse 'v0.4.0^{commit}')
  git -C "$r" tag -a -m "elsewhere" v0.5.0 "$other"
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "a tag on another commit: exit 30"
  has "$OUT" "never moved" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_lightweight_remote_tag() {
  local r="$T/github.com/deviationist/rbx-sdk.git" before
  release_setup 0.5.0
  git -C "$r" tag v0.5.0 "$RELEASE_COMMIT"
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "a lightweight tag is refused"
  has "$OUT" "not an annotated" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_no_merged_pr() {
  local r="$T/github.com/deviationist/rbx-sdk.git" c before
  c=$(git -C "$r" rev-parse 'v0.5.0^{commit}')
  git -C "$r" tag -d v0.5.0 >/dev/null
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "no PR at all: exit 30"
  has "$OUT" "no merged PR" "it says why"
  gh_pr deviationist/rbx-sdk chore/release-0.5.0 31 OPEN false "$c" "" MERGEABLE
  release --tag 0.5.0
  eq "$RC" 30 "an open PR does not count"
  gh_pr deviationist/rbx-sdk chore/release-0.5.0 31 CLOSED false "$c" "" UNKNOWN
  release --tag 0.5.0
  eq "$RC" 30 "a closed PR does not count"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_merge_commit_not_on_main() {
  local r="$T/github.com/deviationist/rbx-sdk.git" before side
  side=$(git -C "$r" rev-parse 'v0.4.2^{commit}')
  if git -C "$r" merge-base --is-ancestor "$side" refs/heads/main; then fail "the fixture commit is on main"; else pass; fi
  git -C "$r" tag -d v0.4.2 >/dev/null
  gh_pr deviationist/rbx-sdk chore/release-0.4.2 32 MERGED false "$side" "$side" UNKNOWN
  before=$(remote_refs)
  release --tag 0.4.2
  eq "$RC" 30 "a merge commit off main: exit 30"
  has "$OUT" "not reachable from main" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_two_merged_prs() {
  local r="$T/github.com/deviationist/rbx-sdk.git" before
  release_setup 0.5.0
  local f="$T/ctl/gh/pr.deviationist__rbx-sdk.chore_release-0.5.0" first
  first=$(cat "$f")
  printf '%s\n%s\n' "$first" "$(printf '%s' "$first" | sed 's/^31/35/; s#/pull/31#/pull/35#')" >"$f"
  eq "$(wc -l <"$f" | tr -d ' ')" 2 "two merged PRs in the fake gh"
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "two merged PRs: exit 30"
  has "$OUT" "more than one merged PR" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_mixed_pr_states() {
  local f="$T/ctl/gh/pr.deviationist__rbx-sdk.chore_release-0.5.0"
  release_setup 0.5.0
  printf '%s\n' "$(sed 's/^31/34/; s#/pull/31#/pull/34#; s/MERGED/OPEN/' "$f")" >>"$f"
  eq "$(wc -l <"$f" | tr -d ' ')" 2 "one merged and one open PR"
  release --tag 0.5.0
  eq "$RC" 0 "the open PR does not count as a second merged one: $OUT"
  eq "$(git -C "$T/github.com/deviationist/rbx-sdk.git" cat-file -t refs/tags/v0.5.0)" tag "the tag was made"
}

case_release_local_tag_on_another_commit() {
  local r="$T/github.com/deviationist/rbx-sdk.git" other before
  release_setup 0.5.0
  other=$(git -C "$r" rev-parse 'v0.4.0^{commit}')
  # a bare clone that holds v0.5.0 locally on another commit, never pushed
  run bash -c ". '$T/sdk/scripts/lib/common.sh'; . '$T/sdk/scripts/lib/remote.sh'; own_clone 'file://$r' '$T/cache/sdk.git' --bare"
  eq "$RC" 0 "the clone is made: $OUT"
  git -C "$T/cache/sdk.git" tag -a -m "stale" v0.5.0 "$other"
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "a leftover local tag on another commit: exit 30"
  has "$OUT" "another commit" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
  eq "$(git -C "$T/cache/sdk.git" rev-parse 'refs/tags/v0.5.0^{commit}')" "$other" "the local tag was not moved"
}

case_release_empty_merge_commit() {
  local r="$T/github.com/deviationist/rbx-sdk.git" c before
  c=$(git -C "$r" rev-parse 'v0.5.0^{commit}')
  git -C "$r" tag -d v0.5.0 >/dev/null
  gh_pr deviationist/rbx-sdk chore/release-0.5.0 31 MERGED false "$c" "" UNKNOWN
  before=$(remote_refs)
  release --tag 0.5.0
  eq "$RC" 30 "an empty mergeCommit: exit 30"
  has "$OUT" "no usable merge commit" "it says why"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_no_version_at_the_merge_commit() {
  local r="$T/github.com/deviationist/rbx-sdk.git" w="$T/nover" c before
  git clone -q "$r" "$w"
  git -C "$w" checkout -q main
  printf '[workspace]\nmembers = []\n' >"$w/Cargo.toml"
  git -C "$w" commit -q -am "no version"
  git -C "$w" push -q origin main:main
  c=$(git -C "$w" rev-parse HEAD)
  gh_pr deviationist/rbx-sdk chore/release-0.7.0 36 MERGED false "$c" "$c" UNKNOWN
  before=$(remote_refs)
  release --tag 0.7.0
  eq "$RC" 30 "no version at the merge commit: exit 30"
  has "$OUT" "is 'none', not 0.7.0" "the none message"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_version_mismatch() {
  local r="$T/github.com/deviationist/rbx-sdk.git" before c
  c=$(git -C "$r" rev-parse 'v0.5.0^{commit}')
  git -C "$r" tag -d v0.5.0 >/dev/null
  # the PR is for 0.5.5 but its merge commit carries 0.5.0
  gh_pr deviationist/rbx-sdk chore/release-0.5.5 33 MERGED false "$c" "$c" UNKNOWN
  before=$(remote_refs)
  release --tag 0.5.5
  eq "$RC" 30 "a version mismatch: exit 30"
  has "$OUT" "not 0.5.5" "it says which versions differ"
  eq "$(remote_refs)" "$before" "nothing pushed"
}

case_release_usage() {
  local before
  before=$(remote_refs)
  release
  eq "$RC" 2 "no arguments: usage"
  has "$OUT" "usage: release.sh --tag" "usage is printed"
  release 0.5.0
  eq "$RC" 2 "a bare version is not accepted"
  release --tag
  eq "$RC" 2 "--tag without a value"
  release --tag 0.5.0 --dry-run
  eq "$RC" 2 "no other flags"
  release --prepare 0.5.0
  eq "$RC" 2 "the prepare step is not part of this script"
  has "$OUT" "follow-up" "the usage names the follow-up"
  release --tag v0.5.0
  eq "$RC" 2 "a leading v is refused"
  release --tag 0.5
  eq "$RC" 2 "a partial version is refused"
  eq "$(remote_refs)" "$before" "nothing pushed"
  if [ -e "$T/cache/sdk.git" ]; then fail "a usage error clones nothing"; else pass; fi
}
