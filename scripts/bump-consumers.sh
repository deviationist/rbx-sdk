#!/usr/bin/env bash
# Carry an rbx-sdk tag to every registered consumer: a branch, the declared
# pins and copied files, the lockfile, the consumer's gate, a push and a PR.
#   bump-consumers.sh [<tag>] [--only <name>] [--dry-run | --check]
# Exit: 0 nothing waits on a person beyond the PRs opened, 10 needs a person
# (an open PR, or a consumer behind under --check), 20 a gate failed, 30
# configuration or infrastructure, 2 usage. The worst result wins.
# Everything is specified in docs/releasing.md.
set -uo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/common.sh
. "$SCRIPT_DIR/lib/common.sh"
# shellcheck source=lib/remote.sh
. "$SCRIPT_DIR/lib/remote.sh"
# shellcheck source=lib/consumer.sh
. "$SCRIPT_DIR/lib/consumer.sh"

usage() { die 2 "usage: bump-consumers.sh [<tag>] [--only <name>] [--dry-run | --check]"; }

TAG=""
ONLY=""
DRY=0
CHECK=0
while [ $# -gt 0 ]; do
  case $1 in
    --dry-run) DRY=1 ;;
    --check) CHECK=1 ;;
    --only)
      [ $# -ge 2 ] || usage
      ONLY=$2
      shift
      ;;
    -*) usage ;;
    *)
      [ -z "$TAG" ] || usage
      TAG=$1
      ;;
  esac
  shift
done
[ "$DRY" -eq 0 ] || [ "$CHECK" -eq 0 ] || usage
if [ -n "$TAG" ]; then
  [[ $TAG =~ ^v${_SEMVER_RE}$ ]] || die 2 "'$TAG' is not a tag of the form v<N>.<N>.<N>[-<pre>]"
fi
RBX_GATE_TIMEOUT=${RBX_GATE_TIMEOUT:-3h}
[[ $RBX_GATE_TIMEOUT =~ ^[0-9]+(\.[0-9]+)?[smhd]?$ ]] || die 30 "RBX_GATE_TIMEOUT must be a duration like 90m (got '$RBX_GATE_TIMEOUT')"
[[ $RBX_MIN_FREE_GB =~ ^[0-9]+$ ]] || die 30 "RBX_MIN_FREE_GB must be a whole number (got '$RBX_MIN_FREE_GB')"
# Read by push_new_ref (lib/remote.sh).
# shellcheck disable=SC2034
DRY_RUN=$DRY

# Every json field and jq expression is the one docs/releasing.md lists.
GH_JSON='number,url,state,isDraft,headRefOid,mergeCommit,mergeable'
GH_JQ='.[] | [.number, .url, .state, .isDraft, .headRefOid, (.mergeCommit.oid // ""), .mergeable] | @tsv'

acquire_lock
WORK=$(mktemp -d) || die 30 "cannot make a temp dir"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 143' TERM INT HUP

SDK_DIR=$RBX_CACHE_DIR/sdk.git
SDK_SLUG=$(github_slug "$RBX_SDK_URL") || die 30 "RBX_SDK_URL is not an accepted GitHub URL"
own_clone "$RBX_SDK_URL" "$SDK_DIR" --bare || die 30 "cannot clone or update the SDK (a moved tag is a configuration error)"

# ---- the tag ---------------------------------------------------------------

if [ -z "$TAG" ]; then
  best=""
  while IFS= read -r t; do
    [[ $t =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || continue
    if [ -z "$best" ] || [ "$(semver_cmp "$t" "$best")" = 1 ]; then best=$t; fi
  done < <(git -C "$SDK_DIR" for-each-ref --format='%(refname:strip=2)' refs/tags)
  [ -n "$best" ] || die 30 "the SDK has no stable v<N>.<N>.<N> tag"
  TAG=$best
fi
git -C "$SDK_DIR" rev-parse -q --verify "refs/tags/$TAG" >/dev/null || die 30 "the SDK has no tag $TAG"
[ "$(git -C "$SDK_DIR" cat-file -t "refs/tags/$TAG")" = tag ] || die 30 "$TAG is not an annotated tag"
TAG_COMMIT=$(git -C "$SDK_DIR" rev-parse "refs/tags/$TAG^{commit}") || die 30 "cannot resolve $TAG"
git -C "$SDK_DIR" merge-base --is-ancestor "$TAG_COMMIT" refs/heads/main || die 30 "$TAG is not reachable from the SDK's main"
sdk_version=$(workspace_version "$SDK_DIR" "$TAG_COMMIT")
[ "$sdk_version" = "${TAG#v}" ] || die 30 "$TAG says '${sdk_version:-nothing}' as its [workspace.package] version, not ${TAG#v}"
BRANCH=chore/rbx-sdk-$TAG
TITLE="chore(deps): pin rbx-sdk $TAG"
MODE=bump
[ "$DRY" -eq 0 ] || MODE=dry-run
[ "$CHECK" -eq 0 ] || MODE=check
log "tag $TAG ($MODE)"

# ---- the registry ----------------------------------------------------------

[ -f "$RBX_CONSUMERS_FILE" ] || die 30 "no registry at $RBX_CONSUMERS_FILE"
ENTRIES=()
while IFS= read -r line || [ -n "$line" ]; do
  case $line in '' | '#'*) continue ;; esac
  ENTRIES+=("$line")
done <"$RBX_CONSUMERS_FILE"
[ "${#ENTRIES[@]}" -gt 0 ] || die 30 "the registry names no consumer"
if [ -n "$ONLY" ]; then
  found=0
  for line in "${ENTRIES[@]}"; do
    read -r n _ <<<"$line"
    [ "$n" = "$ONLY" ] && found=1
  done
  [ "$found" -eq 1 ] || die 2 "no consumer named '$ONLY' in the registry"
fi

# ---- per consumer ----------------------------------------------------------

ROWS=()
WORST=0
C_NAME=""
R_RES="" R_GATE="" R_DET="" R_RC=0

# res <result> <gate> <detail> <exit code>
res() {
  R_RES=$1
  R_GATE=$2
  R_DET=$3
  R_RC=$4
}
cfg() {
  log "$C_NAME: $*"
  res CONFIG - "$*" 30
}

# run_cmd <dir> <logfile> <command>: bash -c in <dir>, niced, under a timeout,
# with every RBX_* variable and the GitHub tokens unset (the lock marker would
# otherwise leak into the consumer's own scripts). The lock's fd 9 is closed
# for the child, so a daemon it starts cannot keep the lock after the run.
run_cmd() {
  local dir=$1 logfile=$2 cmd=$3 v rc
  local -a un=(-u GH_TOKEN -u GITHUB_TOKEN -u GH_ENTERPRISE_TOKEN)
  for v in $(compgen -v RBX_); do un+=(-u "$v"); done
  (cd "$dir" && exec env "${un[@]}" nice -n 10 timeout -k 10 "$RBX_GATE_TIMEOUT" bash -c "$cmd") 9>&- >>"$logfile" 2>&1
  rc=$?
  if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    printf '== timed out after %s\n' "$RBX_GATE_TIMEOUT" >>"$logfile"
  fi
  return "$rc"
}

free_gb() { df -Pk "$1" | awk 'NR == 2 { printf "%d", $4 / 1048576 }'; }

# Lines of `gh pr list`, one TSV line per PR; empty fields become "-" so that
# read does not merge neighbouring tabs.
fill_tsv() { awk -F'\t' -v OFS='\t' '{ for (i = 1; i <= NF; i++) if ($i == "") $i = "-"; print }'; }

# tc_changed <dir> <from> <to>: yes|no, did a toolchain file change between
# the two revisions (for the PR body).
tc_changed() {
  local f
  while IFS= read -r f; do
    case ${f##*/} in rust-toolchain.toml | rust-toolchain) echo yes; return ;; esac
  done < <(git -C "$1" diff --name-only "$2" "$3")
  echo no
}

# open_pr <slug> <base> <draft 0|1> <body file>: gh pr create.
open_pr() {
  local slug=$1 base=$2 draft=$3 body=$4
  local -a extra=()
  [ "$draft" -eq 1 ] && extra+=(--draft)
  "$RBX_GH" pr create --repo "$slug" --base "$base" --head "$BRANCH" \
    --title "$TITLE" --body-file "$body" ${extra[@]+"${extra[@]}"} >/dev/null
}

# show_dry <dir> <body file> <base ref>: what a dry run would have sent.
show_dry() {
  printf '== %s: would open a PR (title: %s)\n' "$C_NAME" "$TITLE"
  printf -- '-- body --\n'
  cat "$2"
  if [ -n "${3:-}" ]; then
    printf -- '-- diff --\n'
    git -C "$1" diff "$3" HEAD
  fi
  printf -- '== end of %s\n' "$C_NAME"
}

# finish_pr <dir> <slug> <base> <baseref> <head> <gate> <gate rc> <body file>:
# the tail of a new bump: the push and the PR, or in a dry run what they would
# have been. A failed gate gives a draft.
finish_pr() {
  local dir=$1 slug=$2 base=$3 baseref=$4 head=$5 gate=$6 gate_rc=$7 body=$8 draft=0
  [ "$gate" != fail ] || draft=1
  push_new_ref "$dir" "$head" "refs/heads/$BRANCH" "$base" || {
    cfg "push refused or lost a race ($BRANCH may exist on the remote now); nothing overwritten"
    return
  }
  if [ "$DRY" -eq 1 ]; then
    show_dry "$dir" "$body" "$baseref"
    if [ "$draft" -eq 1 ]; then res WOULD-OPEN fail "draft, gate exit $gate_rc" 20; else res WOULD-OPEN "$gate" "$BRANCH" 0; fi
    return
  fi
  open_pr "$slug" "$base" "$draft" "$body" || {
    cfg "gh pr create failed; $BRANCH is on the remote, rerun to open the PR"
    return
  }
  if [ "$draft" -eq 1 ]; then
    res OPENED-DRAFT fail "gate exit $gate_rc; see the draft PR" 20
  else
    res OPENED "$gate" "$BRANCH" 0
  fi
}

process_consumer() {
  local name=$1 base=${2:-} url=${3:-} junk=${4:-}
  local slug dir baseref prs n u st dr mg open="" closed=0 merged=0 rsha="" rline line
  local cmp tmp entry file src dst changed_copy gate_rc=0 gate=none log_file head
  local -a changed

  C_NAME=$name
  res CONFIG - "" 30
  if ! [[ $name =~ ^[a-z0-9-]+$ ]]; then
    C_NAME=$(printf '%s' "$name" | tr -c 'a-z0-9-' '?')
    cfg "registry: bad name (use a-z, 0-9 and -)"
    return
  fi
  case " $SEEN " in *" $name "*)
    cfg "registry: the name is listed twice"
    return
    ;;
  esac
  SEEN="$SEEN $name"
  if [ -z "$url" ] || [ -n "$junk" ]; then
    cfg "registry: a line is '<name> <base> <clone url>'"
    return
  fi
  if ! [[ $base =~ ^[A-Za-z0-9][A-Za-z0-9._/-]*$ ]] || ! git check-ref-format "refs/heads/$base"; then
    cfg "registry: bad base branch '$base'"
    return
  fi
  slug=$(github_slug "$url") || {
    cfg "registry: the clone URL is not an accepted GitHub form"
    return
  }
  dir=$RBX_CACHE_DIR/consumers/$name
  own_clone "$url" "$dir" || {
    cfg "cannot clone or update (a folder without the marker, or a moved tag, is a configuration error)"
    return
  }
  baseref=refs/remotes/origin/$base
  git -C "$dir" rev-parse -q --verify "$baseref^{commit}" >/dev/null || {
    cfg "the clone has no branch $base"
    return
  }

  tmp=$WORK/$name
  rm -rf "$tmp"
  mkdir -p "$tmp"
  git -C "$dir" show "$baseref:rbx-sdk.consumer" >"$tmp/decl" 2>/dev/null || {
    cfg "no rbx-sdk.consumer on $base"
    return
  }
  decl_parse "$tmp/decl" || {
    cfg "rbx-sdk.consumer: $DECL_ERR"
    return
  }
  pins_at "$dir" "$baseref" || {
    cfg "pins: $PIN_ERR"
    return
  }
  cmp=$(semver_cmp "$PIN_TAG" "$TAG") || {
    cfg "cannot compare $PIN_TAG with $TAG"
    return
  }
  case $cmp in
    0)
      res UP-TO-DATE - "pins $PIN_TAG" 0
      return
      ;;
    1)
      res AHEAD - "pins $PIN_TAG, newer than $TAG" 0
      return
      ;;
  esac
  local old=$PIN_TAG
  if [ "$CHECK" -eq 1 ]; then
    res BEHIND - "pins $old, behind $TAG" 10
    return
  fi

  # The PRs and the branch on the remote.
  prs=$("$RBX_GH" pr list --repo "$slug" --head "$BRANCH" --state all --json "$GH_JSON" --jq "$GH_JQ") || {
    cfg "gh pr list failed"
    return
  }
  while IFS=$'\t' read -r n u st dr _ _ mg; do
    [ -n "$n" ] || continue
    case $st in
      OPEN) [ -n "$open" ] || open="#$n $u draft=$dr mergeable=$mg" ;;
      CLOSED) closed=1 ;;
      MERGED) merged=1 ;;
    esac
  done < <(fill_tsv <<<"$prs")
  rline=$(git -C "$dir" ls-remote --heads origin "refs/heads/$BRANCH") || {
    cfg "ls-remote failed"
    return
  }
  rsha=$(awk -v r="refs/heads/$BRANCH" '$2 == r { print $1; exit }' <<<"$rline")

  if [ -n "$open" ]; then
    res PR-OPEN - "$open" 10
    return
  fi
  if [ "$merged" -eq 1 ]; then
    cfg "a merged PR exists for $BRANCH but $base still pins $old"
    return
  fi
  if [ -n "$rsha" ] && [ "$closed" -eq 1 ]; then
    res DECLINED - "PR closed unmerged; delete $BRANCH on the remote to bump again" 0
    return
  fi

  # shellcheck disable=SC2034  # the B_* globals are read by body_write
  B_OLD=$old B_NEW=$TAG B_SDK_DIR=$SDK_DIR B_SDK_SLUG=$SDK_SLUG
  # shellcheck disable=SC2034
  B_FILES=$tmp/files B_TAIL=$tmp/tail B_RECOVER=0 B_GATE_RC=0
  : >"$B_TAIL"

  # A branch on the remote and no PR: the push worked and gh pr create failed.
  if [ -n "$rsha" ]; then
    git -C "$dir" cat-file -e "$rsha^{commit}" 2>/dev/null || {
      cfg "$BRANCH exists on the remote, but its head is not in the clone"
      return
    }
    if ! is_script_commit "$dir" "$rsha" "$baseref" "$TAG"; then
      cfg "$BRANCH exists on the remote and is not this script's single commit ($SC_WHY); delete the branch to clear it"
      return
    fi
    git -C "$dir" diff --name-status "$rsha^" "$rsha" >"$B_FILES"
    # shellcheck disable=SC2034
    B_GATE_CMD=$DECL_GATE B_GATE=unknown B_HEAD=$rsha B_RECOVER=1
    B_TC=$(tc_changed "$dir" "$rsha^" "$rsha")
    body_write "$tmp/body"
    if [ "$DRY" -eq 1 ]; then
      show_dry "$dir" "$tmp/body" ""
      res WOULD-OPEN unknown "recover $BRANCH without pushing" 0
      return
    fi
    open_pr "$slug" "$base" 1 "$tmp/body" || {
      cfg "gh pr create failed (the branch is on the remote)"
      return
    }
    res RECOVERED unknown "draft PR opened for the existing $BRANCH" 0
    return
  fi

  # A new branch.
  if ! git -C "$dir" reset -q --hard || ! git -C "$dir" clean -fdq; then
    cfg "cannot reset the clone"
    return
  fi
  git -C "$dir" checkout -q -f -B "$BRANCH" --no-track "$baseref" || {
    cfg "cannot make the branch"
    return
  }
  for entry in "${DECL_PINS[@]}"; do
    file=${entry%%$'\t'*}
    inside_repo "$dir" "$file" || {
      cfg "$file leaves the repo"
      return
    }
  done
  pins_rewrite "$dir" "$TAG" "$tmp/stage" || {
    cfg "pin rewrite: $PIN_ERR"
    return
  }
  changed_copy=0
  for entry in ${DECL_COPIES[@]+"${DECL_COPIES[@]}"}; do
    IFS=$'\t' read -r src dst <<<"$entry"
    if ! inside_repo "$dir" "$dst" || [ -L "$dir/$dst" ]; then
      cfg "$dst leaves the repo or is a symlink"
      return
    fi
    if [ -d "$dir/$dst" ]; then
      cfg "$dst is a directory"
      return
    fi
    git -C "$SDK_DIR" show "refs/tags/$TAG:$src" >"$tmp/copy" 2>/dev/null || {
      cfg "the SDK has no $src at $TAG"
      return
    }
    if ! cmp -s "$tmp/copy" "$dir/$dst"; then
      case ${dst##*/} in rust-toolchain.toml | rust-toolchain) changed_copy=1 ;; esac
    fi
    mkdir -p "$(dirname "$dir/$dst")" || {
      cfg "cannot make the folder for $dst"
      return
    }
    cat "$tmp/copy" >"$dir/$dst" || {
      cfg "cannot write $dst"
      return
    }
  done
  for entry in ${DECL_LOCKS[@]+"${DECL_LOCKS[@]}"}; do
    file=${entry%%$'\t'*}
    inside_repo "$dir" "$file" && [ ! -L "$dir/$file" ] || {
      cfg "$file leaves the repo or is a symlink"
      return
    }
  done
  # The old toolchain's build artefacts would never be used again.
  [ "$changed_copy" -eq 0 ] || rm -rf "$dir/target"

  mkdir -p "$RBX_STATE_DIR/consumers"
  log_file=$RBX_STATE_DIR/consumers/$name-$TAG.log
  : >"$log_file"
  if [ "$DECL_GATE" != none ] || [ "${#DECL_LOCKS[@]}" -gt 0 ]; then
    local free
    free=$(free_gb "$RBX_CACHE_DIR")
    if [ "${free:-0}" -lt "$RBX_MIN_FREE_GB" ]; then
      cfg "only ${free:-0} GB free under the cache dir, RBX_MIN_FREE_GB is $RBX_MIN_FREE_GB"
      return
    fi
  fi
  for entry in ${DECL_LOCKS[@]+"${DECL_LOCKS[@]}"}; do
    IFS=$'\t' read -r file src <<<"$entry"
    printf '== lock (%s): %s\n' "$file" "$src" >>"$log_file"
    run_cmd "$dir" "$log_file" "$src" || {
      tail -n 40 "$log_file" >&2
      cfg "lock command failed or timed out: $src"
      return
    }
  done
  if [ "$DECL_GATE" != none ]; then
    printf '== gate: %s\n' "$DECL_GATE" >>"$log_file"
    log "$name: gate: $DECL_GATE"
    run_cmd "$dir" "$log_file" "$DECL_GATE" || gate_rc=$?
    if [ "$gate_rc" -eq 0 ]; then gate=pass; else gate=fail; fi
  fi

  # The lock and gate commands must leave the clone on the branch.
  if [ "$(git -C "$dir" rev-parse --abbrev-ref HEAD)" != "$BRANCH" ]; then
    cfg "the lock or gate left the clone off $BRANCH; nothing committed"
    return
  fi
  # Only declared files may have changed.
  changed=()
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    file=${line:3}
    if [[ $file == \"* ]] || ! decl_allowed "$file"; then
      cfg "the gate or lock left a change in '$file', which the declaration does not name; nothing committed"
      return
    fi
    changed+=("$file")
  done < <(git -C "$dir" status --porcelain --untracked-files=all)
  [ "${#changed[@]}" -gt 0 ] || {
    cfg "nothing changed"
    return
  }
  pins_eval "$dir" && [ "$PIN_TAG" = "$TAG" ] || {
    cfg "the pins do not hold $TAG after the lock and the gate"
    return
  }
  if ! git -C "$dir" add -- "${changed[@]}" ||
    ! git -C "$dir" commit -q -m "$TITLE" -m "Moves the rbx-sdk pin from $old to $TAG."; then
    cfg "git commit failed (is user.name and user.email set?)"
    return
  fi
  head=$(git -C "$dir" rev-parse HEAD)
  git -C "$dir" diff --name-status "$baseref" HEAD >"$B_FILES"
  # shellcheck disable=SC2034
  B_GATE_CMD=$DECL_GATE B_GATE=$gate B_GATE_RC=$gate_rc B_HEAD=$head
  # shellcheck disable=SC2034
  B_TC=$(tc_changed "$dir" "$baseref" HEAD)
  [ "$gate" != fail ] || tail -n 40 "$log_file" >"$B_TAIL"
  body_write "$tmp/body"

  # Nothing but the script's own commit may be pushed.
  if ! is_script_commit "$dir" "$head" "$baseref" "$TAG"; then
    cfg "the clone holds more than the script's own commit ($SC_WHY); nothing pushed"
    return
  fi
  # A gate that rewrote .git/config could aim the push elsewhere.
  # The raw config values, not `remote get-url`: that applies insteadOf
  # rewrites and ignores pushurl.
  { [ "$(git -C "$dir" config --get remote.origin.url 2>/dev/null)" = "$url" ] &&
    [ -z "$(git -C "$dir" config --get-all remote.origin.pushurl 2>/dev/null)" ]; } || {
    cfg "the clone's origin URL or push URL is not the registry URL any more; nothing pushed"
    return
  }
  finish_pr "$dir" "$slug" "$base" "$baseref" "$head" "$gate" "$gate_rc" "$tmp/body"
}

SEEN=""
for line in "${ENTRIES[@]}"; do
  read -r name base url extra <<<"$line"
  if [ -n "$ONLY" ] && [ "$name" != "$ONLY" ]; then continue; fi
  process_consumer "$name" "${base:-}" "${url:-}" "${extra:-}"
  log "$C_NAME: $R_RES${R_GATE:+ $R_GATE}"
  ROWS+=("$C_NAME"$'\t'"$R_RES"$'\t'"$R_GATE"$'\t'"$R_DET")
  [ "$R_RC" -le "$WORST" ] || WORST=$R_RC
done

# ---- the report ------------------------------------------------------------

{
  printf 'rbx-sdk %s (%s)\n' "$TAG" "$MODE"
  printf '%-16s %-13s %-5s %s\n' NAME RESULT GATE DETAIL
  for row in "${ROWS[@]}"; do
    IFS=$'\t' read -r a b c d <<<"$row"
    printf '%-16s %-13s %-5s %s\n' "$a" "$b" "$c" "$d"
  done
  printf 'exit %s\n' "$WORST"
} >"$WORK/table"
cat "$WORK/table"
mkdir -p "$RBX_STATE_DIR/consumers"
cp "$WORK/table" "$RBX_STATE_DIR/consumers/latest.txt" || log "could not write latest.txt"
exit "$WORST"
