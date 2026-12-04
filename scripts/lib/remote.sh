# shellcheck shell=bash
# Shared by bump-consumers.sh and release.sh. Source it after common.sh.
#
# The guard that holds against a push to the wrong ref is push_new_ref's
# refspec check. The pre-push hook own_clone installs says the same thing, but
# it is a backstop only: `git push --no-verify` and a core.hooksPath setting
# skip it.

# The marker file own_clone writes inside the git dir of a clone it made.
OWN_CLONE_MARKER=rbx-sdk-own-clone

# A version without the leading v: 1.2.3 or 1.2.3-rc.1.
_SEMVER_RE='[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?'

# github_slug <url>: prints <owner>/<repo>. Accepts git@github.com:<o>/<r>.git
# and ssh://git@github.com/<o>/<r>.git. With RBX_TEST=1 only
# file://$RBX_TEST_ROOT/github.com/<o>/<r>.git. Anything else: non-zero.
github_slug() {
  local url=${1:-} rest
  local re='^([A-Za-z0-9][A-Za-z0-9-]*)/([A-Za-z0-9_][A-Za-z0-9._-]*)\.git$'
  if [ "${RBX_TEST:-}" = 1 ]; then
    [ -n "${RBX_TEST_ROOT:-}" ] || return 1
    case $url in
      "file://$RBX_TEST_ROOT/github.com/"*) rest=${url#"file://$RBX_TEST_ROOT/github.com/"} ;;
      *) return 1 ;;
    esac
  else
    case $url in
      git@github.com:*) rest=${url#git@github.com:} ;;
      ssh://git@github.com/*) rest=${url#ssh://git@github.com/} ;;
      *) return 1 ;;
    esac
  fi
  [[ $rest =~ $re ]] || return 1
  printf '%s/%s\n' "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}"
}

# semver_cmp <a> <b>: prints -1, 0 or 1 (a below, equal to, above b) by semver
# precedence; a leading v and +build metadata are ignored. A pre-release is
# lower than its final (v0.6.0-rc.1 < v0.6.0); two pre-releases compare
# identifier by identifier (numeric below alphanumeric, shorter below longer
# on an equal prefix). Not sort -V. Returns 2 for a value that is not semver.
semver_cmp() {
  local LC_ALL=C
  local a=${1#v} b=${2#v}
  a=${a%%+*}
  b=${b%%+*}
  [[ $a =~ ^${_SEMVER_RE}$ && $b =~ ^${_SEMVER_RE}$ ]] || return 2
  local acore=${a%%-*} bcore=${b%%-*} apre="" bpre=""
  [ "$a" = "$acore" ] || apre=${a#*-}
  [ "$b" = "$bcore" ] || bpre=${b#*-}
  local -a ac bc ap bp
  local i n x y
  IFS=. read -r -a ac <<<"$acore"
  IFS=. read -r -a bc <<<"$bcore"
  for i in 0 1 2; do
    if ((10#${ac[i]} < 10#${bc[i]})); then
      echo -1
      return 0
    elif ((10#${ac[i]} > 10#${bc[i]})); then
      echo 1
      return 0
    fi
  done
  if [ -z "$apre" ] && [ -z "$bpre" ]; then
    echo 0
    return 0
  elif [ -z "$apre" ]; then
    echo 1
    return 0
  elif [ -z "$bpre" ]; then
    echo -1
    return 0
  fi
  IFS=. read -r -a ap <<<"$apre"
  IFS=. read -r -a bp <<<"$bpre"
  n=${#ap[@]}
  ((${#bp[@]} >= n)) || n=${#bp[@]}
  for ((i = 0; i < n; i++)); do
    x=${ap[i]}
    y=${bp[i]}
    if [[ $x =~ ^[0-9]+$ && $y =~ ^[0-9]+$ ]]; then
      if ((10#$x < 10#$y)); then
        echo -1
        return 0
      elif ((10#$x > 10#$y)); then
        echo 1
        return 0
      fi
    elif [[ $x =~ ^[0-9]+$ ]]; then
      echo -1
      return 0
    elif [[ $y =~ ^[0-9]+$ ]]; then
      echo 1
      return 0
    elif [[ $x < $y ]]; then
      echo -1
      return 0
    elif [[ $x > $y ]]; then
      echo 1
      return 0
    fi
  done
  if ((${#ap[@]} < ${#bp[@]})); then
    echo -1
  elif ((${#ap[@]} > ${#bp[@]})); then
    echo 1
  else
    echo 0
  fi
}

# The pre-push backstop: only refs/heads/chore/rbx-sdk-<tag> and
# refs/tags/v<version>, and never a delete.
_pre_push_hook() {
  cat <<'HOOK'
#!/bin/sh
# Installed by rbx-sdk's own_clone. A backstop: --no-verify skips it.
while read -r _lref lsha rref _rsha; do
  case $rref in
    refs/heads/chore/rbx-sdk-v[0-9]* | refs/tags/v[0-9]*) ;;
    *)
      echo "pre-push: refusing $rref (only chore/rbx-sdk-<tag> branches and v<version> tags)" >&2
      exit 1
      ;;
  esac
  case $lsha in
    *[!0]*) ;;
    *)
      echo "pre-push: refusing to delete $rref" >&2
      exit 1
      ;;
  esac
done
exit 0
HOOK
}

# own_clone <url> <dir> [--bare]: clone once, with the marker file and the
# pre-push hook; later calls refuse a folder without the marker; then fetch
# (branches may move, tags are never forced).
own_clone() {
  local url=$1 dir=$2 bare=${3:-} gitdir
  if [ ! -e "$dir" ]; then
    # Atomic: build in $dir.tmp, then move; a failure leaves no folder
    # without a marker.
    local tmp="$dir.tmp"
    rm -rf "$tmp"
    mkdir -p "$(dirname "$dir")" || return 1
    if [ "$bare" = --bare ]; then
      git clone -q --bare "$url" "$tmp" || {
        rm -rf "$tmp"
        return 1
      }
    else
      git clone -q "$url" "$tmp" || {
        rm -rf "$tmp"
        return 1
      }
    fi
    gitdir=$(git -C "$tmp" rev-parse --absolute-git-dir) || {
      rm -rf "$tmp"
      return 1
    }
    { mkdir -p "$gitdir/hooks" &&
      _pre_push_hook >"$gitdir/hooks/pre-push" &&
      chmod +x "$gitdir/hooks/pre-push" &&
      printf '%s\n' "$url" >"$gitdir/$OWN_CLONE_MARKER" &&
      mv "$tmp" "$dir"; } || {
      rm -rf "$tmp"
      return 1
    }
  else
    gitdir=$(git -C "$dir" rev-parse --absolute-git-dir 2>/dev/null) || {
      log "own_clone: $dir exists and is not a git repository"
      return 1
    }
    if [ ! -f "$gitdir/$OWN_CLONE_MARKER" ]; then
      log "own_clone: $dir is not a clone made by this script (no marker); not touching it"
      return 1
    fi
  fi
  if [ "$bare" = --bare ]; then
    git -C "$dir" fetch -q origin '+refs/heads/*:refs/heads/*' 'refs/tags/*:refs/tags/*'
  else
    git -C "$dir" fetch -q origin '+refs/heads/*:refs/remotes/origin/*' 'refs/tags/*:refs/tags/*'
  fi
}

# push_new_ref <dir> <sha> <ref> <base>: the one push. Only
# refs/heads/chore/rbx-sdk-v<version> or refs/tags/v<version>, never a branch
# named <base>. The lease expects the ref to be absent, so an existing branch
# or tag is never overwritten. Only an own clone (marker file) is pushed from.
# With DRY_RUN=1 it logs and pushes nothing; any DRY_RUN but unset, 0 or 1 is refused.
push_new_ref() {
  local dir=$1 sha=$2 ref=$3 base=$4 gitdir
  case ${DRY_RUN-0} in
    0 | 1) ;;
    *)
      log "push_new_ref: DRY_RUN must be unset, 0 or 1 (got '$DRY_RUN')"
      return 1
      ;;
  esac
  gitdir=$(git -C "$dir" rev-parse --absolute-git-dir 2>/dev/null) || {
    log "push_new_ref: $dir is not a git repository"
    return 1
  }
  if [ ! -f "$gitdir/$OWN_CLONE_MARKER" ]; then
    log "push_new_ref: $dir is not an own clone (no marker); refusing"
    return 1
  fi
  local branch_re="^refs/heads/chore/rbx-sdk-v${_SEMVER_RE}\$" tag_re="^refs/tags/v${_SEMVER_RE}\$"
  if ! [[ $ref =~ $branch_re || $ref =~ $tag_re ]]; then
    log "push_new_ref: refusing $ref"
    return 1
  fi
  if [ -z "$base" ] || [ "refs/heads/$base" = "$ref" ]; then
    log "push_new_ref: refusing $ref (the base branch)"
    return 1
  fi
  if ! [[ $sha =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]]; then
    log "push_new_ref: '$sha' is not a full object id"
    return 1
  fi
  if [ "${DRY_RUN:-0}" = 1 ]; then
    log "dry run: would push $sha to $ref"
    return 0
  fi
  git -C "$dir" push -q --force-with-lease="$ref:" origin "$sha:$ref"
}
