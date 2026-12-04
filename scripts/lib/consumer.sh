# shellcheck shell=bash
# shellcheck disable=SC2034  # the globals below are read by bump-consumers.sh
# Used by bump-consumers.sh. Source it after common.sh and remote.sh.
# The format and the rules: docs/releasing.md.

# A tag token inside a pin line: v<N>.<N>.<N>[-<pre>].
_TAG_TOKEN_RE='v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?'

# The declaration, filled by decl_parse. DECL_PINS entries are
# "<file><TAB><count><TAB><marker>"; DECL_COPIES "<sdk path><TAB><path>";
# DECL_LOCKS "<lockfile><TAB><command>"; DECL_GATE is the command or "none".
DECL_PINS=()
DECL_COPIES=()
DECL_LOCKS=()
DECL_GATE=""
DECL_ERR=""
# Every file the script may change: pin files, copy targets, lockfiles.
DECL_ALLOWED=()

# rel_path_ok <path>: relative, inside the repo, plain characters, no
# component that is ., .. or .git.
rel_path_ok() {
  local p=$1 part
  local -a parts
  [[ $p =~ ^[A-Za-z0-9._@+-]+(/[A-Za-z0-9._@+-]+)*$ ]] || return 1
  IFS=/ read -r -a parts <<<"$p"
  for part in "${parts[@]}"; do
    case $part in . | .. | .git) return 1 ;; esac
  done
  return 0
}

# decl_parse <file>: reads a declaration. Non-zero with DECL_ERR set on any
# problem; the globals are then not to be used.
decl_parse() {
  local file=$1 line kw a b rest seen_version=0 gate_seen=0 n=0
  DECL_PINS=()
  DECL_COPIES=()
  DECL_LOCKS=()
  DECL_GATE=""
  DECL_ERR=""
  DECL_ALLOWED=()
  while IFS= read -r line || [ -n "$line" ]; do
    n=$((n + 1))
    line=${line%$'\r'}
    [ -n "${line//[[:space:]]/}" ] || continue
    [[ $line =~ ^[[:space:]]*# ]] && continue
    kw="" a="" b="" rest=""
    read -r kw rest <<<"$line"
    if [ "$seen_version" -eq 0 ] && [ "$kw" != version ]; then
      DECL_ERR="line $n: 'version 1' must be the first directive"
      return 1
    fi
    case $kw in
      version)
        if [ "$seen_version" -eq 1 ] || [ "$rest" != 1 ]; then
          DECL_ERR="line $n: unsupported or repeated version '$rest'"
          return 1
        fi
        seen_version=1
        ;;
      pin)
        local extra=""
        read -r a b rest extra <<<"$rest"
        if [ -z "$rest" ] || [ -n "$extra" ]; then
          DECL_ERR="line $n: pin takes <file> <count> <marker>"
          return 1
        fi
        rel_path_ok "$a" || {
          DECL_ERR="line $n: bad path '$a'"
          return 1
        }
        [[ $b =~ ^[1-9][0-9]*$ ]] || {
          DECL_ERR="line $n: bad count '$b'"
          return 1
        }
        DECL_PINS+=("$a"$'\t'"$b"$'\t'"$rest")
        DECL_ALLOWED+=("$a")
        ;;
      copy)
        local extra=""
        read -r a b extra <<<"$rest"
        if [ -z "$b" ] || [ -n "$extra" ]; then
          DECL_ERR="line $n: copy takes <sdk path> <consumer path>"
          return 1
        fi
        if ! rel_path_ok "$a" || ! rel_path_ok "$b"; then
          DECL_ERR="line $n: bad path in copy"
          return 1
        fi
        DECL_COPIES+=("$a"$'\t'"$b")
        DECL_ALLOWED+=("$b")
        ;;
      lock)
        read -r a rest <<<"$rest"
        if [ -z "$rest" ]; then
          DECL_ERR="line $n: lock takes <lockfile> <command>"
          return 1
        fi
        rel_path_ok "$a" || {
          DECL_ERR="line $n: bad path '$a'"
          return 1
        }
        DECL_LOCKS+=("$a"$'\t'"$rest")
        DECL_ALLOWED+=("$a")
        ;;
      gate)
        if [ "$gate_seen" -eq 1 ] || [ -z "$rest" ]; then
          DECL_ERR="line $n: exactly one gate, with a command or 'none'"
          return 1
        fi
        gate_seen=1
        DECL_GATE=$rest
        ;;
      *)
        DECL_ERR="line $n: unknown directive '$kw'"
        return 1
        ;;
    esac
  done <"$file"
  [ "$seen_version" -eq 1 ] || {
    DECL_ERR="empty declaration (no 'version 1')"
    return 1
  }
  [ "$gate_seen" -eq 1 ] || {
    DECL_ERR="no gate directive (use 'gate none' for none)"
    return 1
  }
  [ "${#DECL_PINS[@]}" -gt 0 ] || {
    DECL_ERR="no pin directive"
    return 1
  }
  return 0
}

# decl_allowed <path>: is <path> one of the files the script may change?
decl_allowed() {
  local f
  for f in "${DECL_ALLOWED[@]}"; do
    [ "$f" = "$1" ] && return 0
  done
  return 1
}

# pins_eval <root>: checks every pin directive against the files under <root>.
# Sets PIN_TAG (the one tag every pin line holds) or PIN_ERR.
PIN_TAG=""
PIN_ERR=""
pins_eval() {
  local root=$1 entry file count marker found line toks tag="" t
  PIN_TAG=""
  PIN_ERR=""
  for entry in "${DECL_PINS[@]}"; do
    IFS=$'\t' read -r file count marker <<<"$entry"
    if [ ! -f "$root/$file" ] || [ -L "$root/$file" ]; then
      PIN_ERR="pin file $file is missing or not a regular file"
      return 1
    fi
    found=0
    while IFS= read -r line; do
      found=$((found + 1))
      toks=$(grep -oE "$_TAG_TOKEN_RE" <<<"$line" || true)
      if [ -z "$toks" ] || [ "$(wc -l <<<"$toks")" -ne 1 ]; then
        PIN_ERR="a $file line holding '$marker' must carry exactly one tag token"
        return 1
      fi
      t=$toks
      if [ -z "$tag" ]; then
        tag=$t
      elif [ "$tag" != "$t" ]; then
        PIN_ERR="pins disagree ($tag and $t)"
        return 1
      fi
    done < <(grep -F -e "$marker" -- "$root/$file" || true)
    if [ "$found" -ne "$count" ]; then
      PIN_ERR="$file has $found line(s) holding '$marker', the declaration says $count"
      return 1
    fi
  done
  PIN_TAG=$tag
}

# pins_at <clone dir> <rev>: pins_eval on the files as they are at <rev>.
pins_at() {
  local dir=$1 rev=$2 tmp entry file rc=0
  tmp=$(mktemp -d) || return 1
  for entry in "${DECL_PINS[@]}"; do
    file=${entry%%$'\t'*}
    mkdir -p "$tmp/$(dirname "$file")"
    if [ "$(git -C "$dir" ls-tree "$rev" -- "$file" | cut -c1-6)" = 120000 ]; then
      PIN_TAG=""
      PIN_ERR="pin file $file is a symlink"
      rm -rf "$tmp"
      return 1
    fi
    git -C "$dir" show "$rev:$file" >"$tmp/$file" 2>/dev/null || true
  done
  pins_eval "$tmp" || rc=1
  rm -rf "$tmp"
  return "$rc"
}

# inside_repo <root> <path>: <root>/<path> resolves to a place inside <root>
# (symlinks followed), so a symlink cannot lead a write out of the clone.
inside_repo() {
  local root real
  root=$(realpath -m "$1") || return 1
  real=$(realpath -m "$1/$2") || return 1
  case $real in "$root"/*) return 0 ;; *) return 1 ;; esac
}

# pins_rewrite <root> <tag> <stage>: rewrites every pin line under <root> in a
# copy under <stage>, checks the copy, and only then writes it over <root>.
# Non-zero with PIN_ERR set on any problem. Nothing is written before the
# staged copy is valid, but a failure while writing the pin files (a full
# disk, say) can leave the clone dirty; the next run resets the clone first.
pins_rewrite() {
  local root=$1 tag=$2 stage=$3 entry file marker src
  rm -rf "$stage"
  mkdir -p "$stage"
  for entry in "${DECL_PINS[@]}"; do
    IFS=$'\t' read -r file _ marker <<<"$entry"
    mkdir -p "$stage/$(dirname "$file")"
    src=$root/$file
    [ -f "$stage/$file" ] && src=$stage/$file
    M=$marker T=$tag RE=$_TAG_TOKEN_RE awk '
      BEGIN { m = ENVIRON["M"]; t = ENVIRON["T"]; re = ENVIRON["RE"] }
      index($0, m) && match($0, re) { $0 = substr($0, 1, RSTART - 1) t substr($0, RSTART + RLENGTH) }
      { print }' "$src" >"$stage/$file.new" || {
      PIN_ERR="rewrite of $file failed"
      return 1
    }
    # awk ends the last line with a newline; keep a file that had none.
    if [ -s "$src" ] && [ -n "$(tail -c1 "$src")" ]; then
      truncate -s -1 "$stage/$file.new"
    fi
    mv "$stage/$file.new" "$stage/$file"
  done
  # Staged files that no pin names are absent, so check the whole set: stage
  # holds every pin file.
  pins_eval "$stage" || return 1
  if [ "$PIN_TAG" != "$tag" ]; then
    PIN_ERR="the rewrite holds $PIN_TAG, not $tag"
    return 1
  fi
  for entry in "${DECL_PINS[@]}"; do
    file=${entry%%$'\t'*}
    cat "$stage/$file" >"$root/$file" || {
      PIN_ERR="writing $file failed"
      return 1
    }
  done
}

# workspace_version <git dir> <rev>: [workspace.package] version at <rev>.
workspace_version() {
  git -C "$1" show "$2:Cargo.toml" 2>/dev/null | awk '
    /^\[/ { sec = ($0 ~ /^\[workspace\.package\][[:space:]]*(#.*)?$/) }
    sec && /^version[[:space:]]*=/ {
      sub(/^[^=]*=[[:space:]]*"/, ""); sub(/".*$/, ""); print; exit
    }'
}

# is_script_commit <clone dir> <sha> <origin base ref> <tag>
# True when <sha> is exactly the commit this script makes: one parent, the
# parent reachable from the base, the subject, only declared files changed,
# and the pins holding <tag>. Sets SC_WHY when false.
SC_WHY=""
is_script_commit() {
  local dir=$1 sha=$2 baseref=$3 tag=$4 parents parent f
  local -a ps
  parents=$(git -C "$dir" rev-list --parents -n1 "$sha") || {
    SC_WHY="cannot read the branch head"
    return 1
  }
  read -r -a ps <<<"$parents"
  if [ "${#ps[@]}" -ne 2 ]; then
    SC_WHY="the head does not have exactly one parent"
    return 1
  fi
  parent=${ps[1]}
  git -C "$dir" merge-base --is-ancestor "$parent" "$baseref" || {
    SC_WHY="the parent is not on the base branch"
    return 1
  }
  if [ "$(git -C "$dir" log -1 --format=%s "$sha")" != "chore(deps): pin rbx-sdk $tag" ]; then
    SC_WHY="the subject differs"
    return 1
  fi
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    if ! decl_allowed "$f"; then
      SC_WHY="it changes $f, which the declaration does not name"
      return 1
    fi
  done < <(git -C "$dir" diff --name-only "$parent" "$sha")
  pins_at "$dir" "$sha" || {
    SC_WHY="its pins: $PIN_ERR"
    return 1
  }
  if [ "$PIN_TAG" != "$tag" ]; then
    SC_WHY="its pins hold $PIN_TAG, not $tag"
    return 1
  fi
  return 0
}

# sanitize: a filter for text that goes into the PR body from a log or a
# commit subject: no ANSI escapes or control characters, no run of tildes
# that could close the fence, no working @mention.
sanitize() {
  local esc
  esc=$(printf '\033')
  LC_ALL=C sed "s#${esc}\[[0-9;?]*[ -/]*[@-~]##g" | LC_ALL=C tr -d '\000-\010\013\014\016-\037' | sed -e 's/~~/~ ~/g' -e 's/@/@ /g'
}

# body_write <file>: the PR body, written once. Reads these globals:
# B_OLD B_NEW B_GATE_CMD B_GATE (pass|fail|none|unknown) B_GATE_RC B_HEAD
# B_TC (yes|no) B_RECOVER (0|1) B_SDK_DIR B_SDK_SLUG B_FILES (a file with
# name-status lines) B_TAIL (a file with the last gate log lines).
# shellcheck disable=SC2016  # backticks are Markdown here
body_write() {
  local out=$1 line
  {
    printf 'Moves the rbx-sdk pin from `%s` to `%s`.\n\n' "$B_OLD" "$B_NEW"
    printf -- '- Toolchain file changed: %s\n' "$B_TC"
    if [ "$B_GATE_CMD" = none ]; then
      printf -- '- Gate: none declared; this repo'"'"'s own CI on the PR is the gate\n'
    else
      printf -- '- Gate: `%s`\n' "$B_GATE_CMD"
    fi
    printf -- '- Head: `%s`\n' "$B_HEAD"
    printf -- '- Gate result: %s\n\n' "$B_GATE"
    if [ "$B_RECOVER" = 1 ]; then
      printf 'An earlier run pushed this branch, but its PR could not be opened. The gate result is unknown: run the gate on this branch before merging.\n\n'
    fi
    if [ "$B_GATE" = fail ]; then
      printf 'The gate failed with exit code %s. Last lines of its log:\n\n~~~~text\n' "$B_GATE_RC"
      sanitize <"$B_TAIL"
      printf '~~~~\n\n'
    fi
    printf '## SDK changes\n\n'
    if git -C "$B_SDK_DIR" rev-parse -q --verify "refs/tags/$B_OLD^{commit}" >/dev/null; then
      local n=0
      while IFS= read -r line; do
        n=$((n + 1))
        [ "$n" -le 50 ] || {
          printf -- '- (more in the compare link)\n'
          break
        }
        printf -- '- `` %s ``\n' "$(printf '%s' "$line" | sanitize)"
      done < <(git -C "$B_SDK_DIR" log --first-parent --format=%s "refs/tags/$B_OLD..refs/tags/$B_NEW")
      [ "$n" -gt 0 ] || printf -- '- (no commits between the tags on the first-parent line)\n'
    else
      printf -- '- `%s` is not a tag of the SDK, so no commit list.\n' "$B_OLD"
    fi
    printf '\nCompare: https://github.com/%s/compare/%s...%s\n\n' "$B_SDK_SLUG" "$B_OLD" "$B_NEW"
    printf '## Files changed\n\n~~~~text\n'
    cat "$B_FILES"
    printf '~~~~\n\n'
    printf '## What a person does next\n\n'
    if [ "$B_GATE" = fail ] || [ "$B_RECOVER" = 1 ]; then
      printf 'This is a draft. Fix the code on this branch until the gate passes (or run the gate, when its result is unknown), mark the PR ready and merge it.\n'
    elif [ "$B_GATE" = none ]; then
      printf 'Wait for this repo'"'"'s CI on the PR, review the diff and merge.\n'
    else
      printf 'Review the diff and merge.\n'
    fi
  } >"$out"
}
