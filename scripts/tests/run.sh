#!/usr/bin/env bash
# Script tests. No network: upstream and mirror are bare repos in a temp dir,
# and cargo, rustup, make and sendmail are stubs on PATH. Nothing here can
# reach GitHub, the real mirror or a real mailbox.
set -uo pipefail

# Nothing from the caller's RBX_* environment may leak in (a bump runs
# `make check` from inside a locked script, so RBX_LOCK_HELD can be set).
for v in $(compgen -v RBX_); do unset "$v"; done

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRIPTS="$(cd "$HERE/.." && pwd)"
TMP_BASE="${TMPDIR:-/tmp}"
FAILS="$(mktemp)"
PASSES="$(mktemp)"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.test
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.test

fail() { echo "  FAIL: $*" >&2; echo x >>"$FAILS"; }
pass() { echo x >>"$PASSES"; }
eq() { if [ "$1" = "$2" ]; then pass; else fail "$3 (expected '$2', got '$1')"; fi; }
has() { if grep -q -- "$2" <<<"$1"; then pass; else fail "$3 (no '$2' in: $(head -c 300 <<<"$1"))"; fi; }
hasnt() { if grep -q -- "$2" <<<"$1"; then fail "$3 (found '$2')"; else pass; fi; }

# ---- the world ------------------------------------------------------------

world() {
  T="$(mktemp -d "$TMP_BASE/rbx-script-test.XXXXXX")"
  T="$(cd "$T" && pwd -P)"
  mkdir -p "$T/bin" "$T/ctl/mail" "$T/ctl/gh" "$T/golden/baselines/v1.11.0" "$T/cache" "$T/state" "$T/home"
  : >"$T/ctl/calls.log"
  echo "1.99.0-x86_64-unknown-linux-gnu" >"$T/ctl/toolchains"
  build_stubs
  build_upstream
  git init -q --bare -b main "$T/mirror.git"
  build_sdk
  build_sdk_remote
  echo '{"results":{}}' >"$T/golden/baselines/v1.11.0/default.json"
  echo '{"results":{"a":1}}' >"$T/golden/baselines/v1.11.0/rbxport.json"
}

teardown() {
  # The test-copy cases leave read-only bases (chmod a-w) behind.
  chmod -R u+w "$T" 2>/dev/null
  rm -rf "$T"
}

mkc() { # <dir> <channel> <message>: a commit whose rust-toolchain.toml has the channel
  printf '[toolchain]\nchannel = "%s"\n' "$2" >"$1/rust-toolchain.toml"
  echo "$3" >>"$1/log.txt"
  git -C "$1" add -A
  git -C "$1" commit -q -m "$3"
}

build_upstream() {
  local w="$T/upwork"
  git init -q -b main "$w"
  mkc "$w" 1.98.0 c0
  git -C "$w" tag v1.10.0
  mkc "$w" 1.99.0 c1
  git -C "$w" tag v1.11.0
  git -C "$w" checkout -q -b triodeb
  mkc "$w" 1.99.0 c3
  git -C "$w" tag triode-v1.12.0
  git -C "$w" checkout -q -b devb
  mkc "$w" 1.99.0 c4
  git -C "$w" checkout -q main
  mkc "$w" 1.100.0 c2
  git -C "$w" tag v1.12.0
  git -C "$w" tag v1.12.0-b
  git -C "$w" checkout -q --orphan orph
  git -C "$w" rm -rq -f . >/dev/null
  mkc "$w" 1.99.0 o1
  git -C "$w" tag triode-v0.1.0
  git -C "$w" checkout -q main
  git init -q --bare -b main "$T/up.git"
  git -C "$w" push -q "$T/up.git" main:main devb:dev main:stray --tags
}

build_sdk() {
  local s="$T/sdk"
  mkdir -p "$s/crates/rbx-sdk/src"
  git init -q -b main "$s"
  {
    echo '[workspace.dependencies]'
    for c in analysis audio db index; do
      echo "rbl-$c = { git = \"file://$T/mirror.git\", tag = \"v1.11.0\" }"
    done
    echo 'serde = { version = "1", features = ["derive"] }'
  } >"$s/Cargo.toml"
  printf '/// doc\npub const UPSTREAM_TAG: &str = "v1.11.0";\n' >"$s/crates/rbx-sdk/src/version.rs"
  # Upstream's files have no comment: a rewrite that copied theirs would drop this one.
  printf '[toolchain]\n# Ours: the channel is upstream at the pin.\nchannel = "1.99.0"\n' >"$s/rust-toolchain.toml"
  echo "# lock" >"$s/Cargo.lock"
  echo "/golden/local/" >"$s/.gitignore"
  cp -r "$SCRIPTS" "$s/scripts"
  rm -rf "$s/scripts/tests"
  git -C "$s" add -A
  git -C "$s" commit -q -m init
}

# A bare rbx-sdk remote in the registry's layout: $T/github.com/<owner>/<repo>.git.
# main: v0.4.0 (annotated), v0.4.1 (lightweight), v0.5.0 (annotated, with a
# different toolchain file), v0.6.0-rc.1 (annotated). v0.4.2 (annotated) sits
# on a side branch, off main. Every commit's [workspace.package] version
# equals its tag. A case that needs a final v0.6.0 adds it itself.
sdk_ver_commit() { # <dir> <version> <channel> <message>
  printf '[workspace.package]\nversion = "%s"\n' "$2" >"$1/Cargo.toml"
  printf '[toolchain]\nchannel = "%s"\n' "$3" >"$1/rust-toolchain.toml"
  git -C "$1" add -A
  git -C "$1" commit -q -m "$4"
}

build_sdk_remote() {
  local w="$T/sdkwork" r="$T/github.com/deviationist/rbx-sdk.git"
  mkdir -p "$T/github.com/deviationist"
  git init -q -b main "$w"
  sdk_ver_commit "$w" 0.4.0 1.99.0 "release 0.4.0"
  git -C "$w" tag -a -m "rbx-sdk 0.4.0" v0.4.0
  git -C "$w" checkout -q -b side
  sdk_ver_commit "$w" 0.4.2 1.99.0 "side 0.4.2"
  git -C "$w" tag -a -m "rbx-sdk 0.4.2" v0.4.2
  git -C "$w" checkout -q main
  sdk_ver_commit "$w" 0.4.1 1.99.0 "release 0.4.1"
  git -C "$w" tag v0.4.1
  sdk_ver_commit "$w" 0.5.0 1.100.0 "release 0.5.0"
  git -C "$w" tag -a -m "rbx-sdk 0.5.0" v0.5.0
  sdk_ver_commit "$w" 0.6.0-rc.1 1.100.0 "release 0.6.0-rc.1"
  git -C "$w" tag -a -m "rbx-sdk 0.6.0-rc.1" v0.6.0-rc.1
  git init -q --bare -b main "$r"
  git -C "$w" push -q "$r" main:main side:side --tags
}

build_stubs() {
  cat >"$T/bin/cargo" <<'EOF'
#!/usr/bin/env bash
ctl=$RBX_STUB_CTL
ident=$(grep -m1 -E '^rbl-' Cargo.toml | sed -nE 's/.*[ ,{](tag|rev) = "([^"]*)".*/\2/p')
chan=$(sed -nE 's/^channel *= *"([^"]*)".*/\1/p' rust-toolchain.toml)
echo "cargo $* | pin=$ident chan=$chan target=${CARGO_TARGET_DIR:-}" >>"$ctl/calls.log"
rc_for() { # <name> <key>
  if [ -f "$ctl/$1.$2" ]; then cat "$ctl/$1.$2"; elif [ -f "$ctl/$1" ]; then cat "$ctl/$1"; else echo 0; fi
}
if [ -f "$ctl/cargo_grow" ] && [ -n "${CARGO_TARGET_DIR:-}" ]; then
  mkdir -p "$CARGO_TARGET_DIR"
  dd if=/dev/zero of="$CARGO_TARGET_DIR/grown.bin" bs=1024 count="$(cat "$ctl/cargo_grow")" 2>/dev/null
fi
case $1 in
  update)
    rc=$(rc_for update "$ident")
    [ "$rc" -ne 0 ] && [ -f "$ctl/update_msg" ] && cat "$ctl/update_msg" >&2
    exit "$rc"
    ;;
  test)
    [ -f "$ctl/test_sleep" ] && sleep "$(cat "$ctl/test_sleep")"
    case "$*" in
      *"--test usb_selection"*)
        empty=no
        [ -d "$HOME" ] && [ -z "$(ls -A "$HOME")" ] && empty=yes
        echo "empty=$empty RBX_SDK_USB_TESTS=${RBX_SDK_USB_TESTS:-} HOME=$HOME XDG_CONFIG_HOME=${XDG_CONFIG_HOME:-}" >>"$ctl/usb-env.log"
        ;;
    esac
    case "$*" in
      *rekordbox,test-support,write*)
        if [ -f "$ctl/test_write.$ident" ]; then
          echo "test add_track::the_row_and_the_files ... FAILED"
          exit "$(cat "$ctl/test_write.$ident")"
        fi
        ;;
      *rekordbox*)
        if [ -f "$ctl/test_rk.$ident" ]; then
          echo "test tags::read::reads_title ... FAILED"
          exit "$(cat "$ctl/test_rk.$ident")"
        fi
        ;;
    esac
    exit "$(rc_for test "$ident")"
    ;;
  fetch) exit "$(rc_for fetch "$ident")" ;;
  build) exit 0 ;;
  run)
    args=("$@")
    sub=""
    cset=""
    out=""
    file=""
    for ((i = 0; i < ${#args[@]}; i++)); do
      case ${args[$i]} in
        compare | baseline) sub=${args[$i]} ;;
        --set) cset=${args[$((i + 1))]} ;;
        --results-out) out=${args[$((i + 1))]} ;;
        --baseline-file) file=1 ;;
      esac
    done
    [ -f "$ctl/compare_sleep" ] && sleep "$(cat "$ctl/compare_sleep")"
    if [ "$sub" = compare ]; then
      key="$ident@$chan${file:++file}"
      [ -n "$out" ] && echo "{\"stub\":\"$key\"}" >"$out"
      echo "compare set=$cset $key" >>"$ctl/calls.log"
      if [ -f "$ctl/compare.$key:$cset" ]; then exit "$(cat "$ctl/compare.$key:$cset")"; fi
      exit "$(rc_for compare "$key")"
    fi
    exit 0
    ;;
esac
exit 0
EOF
  cat >"$T/bin/rustup" <<'EOF'
#!/usr/bin/env bash
ctl=$RBX_STUB_CTL
echo "rustup $*" >>"$ctl/calls.log"
if [ "$1 $2" = "toolchain list" ]; then cat "$ctl/toolchains"; fi
if [ "$1 $2" = "toolchain install" ]; then echo "$3-x86_64-unknown-linux-gnu" >>"$ctl/toolchains"; fi
exit 0
EOF
  # Unquoted: bakes in the ctl dir, because bump runs make without RBX_* variables.
  cat >"$T/bin/make" <<EOF
#!/usr/bin/env bash
echo "make \$* lockheld=\${RBX_LOCK_HELD:-unset}" >>"$T/ctl/calls.log"
if [ -f "$T/ctl/make_rc" ]; then exit "\$(cat "$T/ctl/make_rc")"; fi
exit 0
EOF
  cat >"$T/bin/sendmail" <<'EOF'
#!/usr/bin/env bash
d=$RBX_STUB_CTL/mail
n=$(find "$d" -name 'mail-*.txt' | wc -l)
echo "$*" >"$d/args-$n"
cat >"$d/mail-$n.txt"
[ -f "$RBX_STUB_CTL/sendmail_rc" ] && exit "$(cat "$RBX_STUB_CTL/sendmail_rc")"
exit 0
EOF
  # The fake gh: exactly the surface docs/releasing.md lists, exit 99 on
  # anything else. PR state lives in $T/ctl/gh/pr.<owner>__<repo>.<branch with
  # / as _> as one TSV line (number, url, state, isDraft, headRefOid,
  # mergeCommit oid, mergeable); `pr create` writes one. Every call goes to
  # calls.log. A file $T/ctl/gh/create_fail_once makes the next `pr create`
  # fail once.
  cat >"$T/bin/gh" <<EOF
#!/usr/bin/env bash
ctl=$T/ctl
root=$T
EOF
  cat >>"$T/bin/gh" <<'EOF'
echo "gh $*" >>"$ctl/calls.log"
JQ='.[] | [.number, .url, .state, .isDraft, .headRefOid, (.mergeCommit.oid // ""), .mergeable] | @tsv'
JSON='number,url,state,isDraft,headRefOid,mergeCommit,mergeable'
unknown() { echo "fake gh: unsupported call: $*" >&2; exit 99; }
[ $# -ge 2 ] || unknown "$@"
cmd="$1 $2"
shift 2
repo="" head="" state="" json="" jq="" base="" title="" bodyfile="" draft=0
while [ $# -gt 0 ]; do
  case $1 in
    --repo) repo=${2-}; shift 2 ;;
    --head) head=${2-}; shift 2 ;;
    --state) state=${2-}; shift 2 ;;
    --json) json=${2-}; shift 2 ;;
    --jq) jq=${2-}; shift 2 ;;
    --base) base=${2-}; shift 2 ;;
    --title) title=${2-}; shift 2 ;;
    --body-file) bodyfile=${2-}; shift 2 ;;
    --draft) draft=1; shift ;;
    *) unknown "$cmd $1" ;;
  esac
done
[ -n "$repo" ] || unknown "$cmd without --repo"
key="$ctl/gh/pr.${repo/\//__}.${head//\//_}"
case $cmd in
  "pr list")
    { [ -n "$head" ] && [ "$json" = "$JSON" ] && [ "$jq" = "$JQ" ]; } || unknown "pr list with other flags"
    case $state in all | open | closed | merged) ;; *) unknown "pr list --state $state" ;; esac
    [ -f "$key" ] || exit 0
    case $state in
      open) awk -F'\t' '$3 == "OPEN"' "$key" ;;
      closed) awk -F'\t' '$3 == "CLOSED"' "$key" ;;
      merged) awk -F'\t' '$3 == "MERGED"' "$key" ;;
      *) cat "$key" ;;
    esac
    ;;
  "pr create")
    { [ -n "$base" ] && [ -n "$head" ] && [ -n "$title" ] && [ -f "$bodyfile" ]; } || unknown "pr create with other flags"
    if [ -f "$ctl/gh/create_fail_once" ]; then
      rm -f "$ctl/gh/create_fail_once"
      echo "fake gh: pr create failed (switch)" >&2
      exit 1
    fi
    n=$(($(cat "$ctl/gh/counter" 2>/dev/null || echo 0) + 1))
    echo "$n" >"$ctl/gh/counter"
    oid=$(git --git-dir="$root/github.com/$repo.git" rev-parse "refs/heads/$head" 2>/dev/null || true)
    url="https://github.example.test/$repo/pull/$n"
    isdraft=false
    [ "$draft" = 1 ] && isdraft=true
    printf '%s\t%s\tOPEN\t%s\t%s\t\tMERGEABLE\n' "$n" "$url" "$isdraft" "$oid" >"$key"
    printf 'repo=%s base=%s head=%s draft=%s\ntitle=%s\n' "$repo" "$base" "$head" "$draft" "$title" >"$ctl/gh/created.$n"
    cat "$bodyfile" >"$ctl/gh/body.$n"
    echo "$url"
    ;;
  *) unknown "$cmd" ;;
esac
EOF
  chmod +x "$T/bin/"*
}

envrun() {
  env -u GH_TOKEN -u GITHUB_TOKEN RBX_TEST=1 RBX_TEST_ROOT="$T" \
    RBX_UPSTREAM_URL="file://$T/up.git" RBX_MIRROR_URL="file://$T/mirror.git" \
    RBX_SDK_URL="file://$T/github.com/deviationist/rbx-sdk.git" RBX_GH="$T/bin/gh" \
    RBX_CACHE_DIR="$T/cache" RBX_STATE_DIR="$T/state" RBX_SENDMAIL="$T/bin/sendmail" \
    RBX_MAILTO=ops@example.test RBX_GOLDEN_DIR="$T/golden" RBX_STUB_CTL="$T/ctl" \
    HOME="$T/home" PATH="$T/bin:$PATH" "$@"
}

run() { OUT=$(envrun "$@" 2>&1); RC=$?; }
usha() { git -C "$T/up.git" rev-parse "$1^{commit}"; }
setrc() { printf '%s\n' "$2" >"$T/ctl/$1"; }
mails() { find "$T/ctl/mail" -name 'mail-*.txt' | wc -l; }
calls() { grep -c -- "$1" "$T/ctl/calls.log" || true; }
report() { cat "$T/state/canary/latest.txt" 2>/dev/null; }
canary() { run "$T/sdk/scripts/canary.sh" "$@"; }
# Fake gh state: gh_pr <owner/repo> <branch> <number> <OPEN|CLOSED|MERGED> <isDraft> <headRefOid> <mergeCommit oid or ""> <mergeable>
gh_pr() {
  printf '%s\thttps://github.example.test/%s/pull/%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$3" "$1" "$3" "$4" "$5" "$6" "$7" "$8" >"$T/ctl/gh/pr.${1/\//__}.${2//\//_}"
}
gh_fail_create_once() { : >"$T/ctl/gh/create_fail_once"; }
clear_cache() { rm -f "$T/state/canary/verdicts.tsv"; }
# v1.12.0 (the stable candidate) counts as already mailed, for cases about other mail.
seed_clean_mailed() { mkdir -p "$T/state/canary"; printf "v1.12.0\tseeded\n" >"$T/state/canary/clean-mailed.tsv"; }

sdk_change() { # a commit that changes SDK code: the cache key changes
  echo "// change $RANDOM$RANDOM" >>"$T/sdk/crates/rbx-sdk/src/lib.rs"
  git -C "$T/sdk" add -A
  git -C "$T/sdk" commit -q -m "sdk change"
}
docs_change() { # a commit outside the canary's inputs: the cache key stays
  mkdir -p "$T/sdk/docs"
  echo "note $RANDOM$RANDOM" >>"$T/sdk/docs/notes.md"
  git -C "$T/sdk" add -A
  git -C "$T/sdk" commit -q -m "docs change"
}

# ---- cases ----------------------------------------------------------------

case_sync_pushes_exactly_and_is_idempotent() {
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 0 "sync exit"
  want=$(git -C "$T/up.git" for-each-ref --format='%(objectname) %(refname)' refs/tags refs/heads/main refs/heads/dev)
  got=$(git -C "$T/mirror.git" for-each-ref --format='%(objectname) %(refname)')
  eq "$got" "$want" "mirror holds exactly main, dev and the tags"
  hasnt "$got" "refs/heads/stray" "no stray branch in the mirror"
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 0 "second sync exit"
  has "$OUT" "new tags pushed: 0" "second sync pushes no tags"
  git -C "$T/upwork" tag v1.13.0 main
  git -C "$T/upwork" push -q "$T/up.git" v1.13.0
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 0 "sync after a new tag"
  has "$(git -C "$T/mirror.git" tag)" "v1.13.0" "new tag reaches the mirror"
  eq "$(mails)" 0 "no mail on a good sync"
}

case_moved_tag_stops_sync() {
  run "$T/sdk/scripts/mirror-sync.sh"
  before=$(git -C "$T/mirror.git" rev-parse v1.12.0)
  git -C "$T/upwork" tag -f v1.12.0 "$(git -C "$T/upwork" rev-parse triodeb)" >/dev/null
  git -C "$T/upwork" tag v1.14.0 main
  git -C "$T/upwork" push -q -f "$T/up.git" v1.12.0 v1.14.0
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "moved tag exits 30"
  eq "$(git -C "$T/mirror.git" rev-parse v1.12.0)" "$before" "mirror keeps its tag"
  hasnt "$(git -C "$T/mirror.git" tag)" "v1.14.0" "nothing pushed after the anomaly"
  eq "$(mails)" 1 "one mail"
  has "$(cat "$T"/ctl/mail/mail-0.txt)" "v1.12.0" "mail names the tag"
  has "$(cat "$T"/ctl/mail/args-0)" "-t -i" "sendmail called with -t -i"
  has "$(cat "$T"/ctl/mail/mail-0.txt)" "^To: ops@example.test" "To header"
  # canary run: sync failure always mails and exits 30
  rm -f "$T"/ctl/mail/*
  canary
  eq "$RC" 30 "canary exits 30 on a failed sync"
  eq "$(mails)" 1 "canary sync failure mails again"
  # a mirror tag that differs from upstream's, with a fresh cache
  rm -rf "$T/cache/upstream.git"
  git -C "$T/upwork" tag -f v1.12.0 "$(git -C "$T/upwork" rev-parse main)" >/dev/null
  git -C "$T/upwork" push -q -f "$T/up.git" v1.12.0
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 0 "a restored upstream tag syncs again"
  git -C "$T/upwork" tag v7.7.7 "$(git -C "$T/upwork" rev-parse v1.11.0)"
  git -C "$T/upwork" push -q "$T/mirror.git" v7.7.7
  git -C "$T/upwork" tag -f v7.7.7 main >/dev/null
  git -C "$T/upwork" push -q -f "$T/up.git" v7.7.7
  rm -rf "$T/cache/upstream.git"
  run "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "mirror tag differing from upstream's exits 30"
}

case_candidate_selection() {
  seed_clean_mailed
  setrc compare.dummy 0
  canary
  eq "$RC" 0 "all clean exits 0"
  r=$(report)
  has "$r" "^v1.12.0 .* CLEAN$" "v1.12.0 is a candidate"
  has "$r" "^triode-v1.12.0 .* CLEAN$" "descendant triode tag is a candidate"
  has "$r" "^triode-v0.1.0 .*(advisory)" "non-descendant triode tag is advisory"
  has "$r" "^dev .*(advisory)" "dev is advisory"
  hasnt "$r" "v1.10.0" "older v* line ignored"
  eq "$(grep -c "$(usha v1.12.0 | cut -c1-12)" <<<"$r")" 1 "two tags on one commit collapse to one candidate"
  hasnt "$r" "v1.12.0-b" "duplicate tag not listed"
  eq "$(mails)" 0 "no mail when clean"
}

case_pin_rewrite() {
  up="$T/up.git"
  run "$T/sdk/scripts/mirror-sync.sh"
  has "$(cat "$T/sdk/rust-toolchain.toml")" "^# Ours: " "the SDK's toolchain file has its own comment"
  hasnt "$(git -C "$up" show v1.12.0:rust-toolchain.toml)" "^#" "upstream's has none"
  for kind in tag rev; do
    rm -rf "$T/tree"
    cp -r "$T/sdk" "$T/tree"
    if [ "$kind" = tag ]; then val=v1.12.0; else val=$(usha v1.12.0); fi
    out=$(envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$T/cache/upstream.git' $kind $val" 2>&1)
    eq "$?" 0 "pin_rewrite $kind: $out"
    eq "$(grep -c "^rbl-.*git = \"file://$T/mirror.git\", $kind = \"$val\" }" "$T/tree/Cargo.toml")" 4 "all four rbl lines carry $kind $val"
    hasnt "$(cat "$T/tree/Cargo.toml")" "v1.11.0" "no old pin left ($kind)"
    has "$(cat "$T/tree/crates/rbx-sdk/src/version.rs")" "UPSTREAM_TAG: &str = \"$val\";" "UPSTREAM_TAG ($kind)"
    eq "$(cat "$T/tree/rust-toolchain.toml")" "$(sed 's/^channel = .*/channel = "1.100.0"/' "$T/sdk/rust-toolchain.toml")" \
      "upstream's channel, the rest of the toolchain file ours ($kind)"
    has "$(cat "$T/tree/Cargo.toml")" "serde = " "other lines untouched"
  done
  before=$(cat "$T/tree/Cargo.toml" "$T/tree/rust-toolchain.toml" "$T/tree/crates/rbx-sdk/src/version.rs")
  if envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$T/cache/upstream.git' tag v0.0.0-nope" >/dev/null 2>&1; then
    fail "pin_rewrite must fail for a ref upstream lacks"
  else pass; fi
  eq "$(cat "$T/tree/Cargo.toml" "$T/tree/rust-toolchain.toml" "$T/tree/crates/rbx-sdk/src/version.rs")" "$before" "a failed pin_rewrite changes nothing"
  # a manifest without a matching line fails before anything is written
  sed -i 's/^serde.*//; s/^rbl-.*//' "$T/tree/Cargo.toml"
  before=$(cat "$T/tree/rust-toolchain.toml" "$T/tree/crates/rbx-sdk/src/version.rs")
  if envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$T/cache/upstream.git' tag v1.12.0" >/dev/null 2>&1; then
    fail "pin_rewrite must fail without rbl-* lines"
  else pass; fi
  eq "$(cat "$T/tree/rust-toolchain.toml" "$T/tree/crates/rbx-sdk/src/version.rs")" "$before" "nothing written when the manifest is invalid"
}

# Only the channel comes from upstream's toolchain file. Its comments and
# spacing do not count; any other setting that differs from ours stops the
# rewrite, shows the difference, and writes nothing.
case_pin_rewrite_toolchain() {
  local u="$T/tcup" ours files before
  git init -q -b main "$u"
  tc_tag() { # <tag>, the toolchain file on stdin: an upstream commit tagged <tag>
    cat >"$u/rust-toolchain.toml"
    git -C "$u" add -A
    git -C "$u" commit -q -m "$1"
    git -C "$u" tag "$1"
  }
  pin_tc() { # <tag>: pin_rewrite of the tree to <tag> of that upstream
    OUT=$(envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$u' tag $1" 2>&1)
    RC=$?
  }
  cp -r "$T/sdk" "$T/tree"
  ours='[toolchain]
# Ours: the channel is upstream at the pin, and this comment stays.
channel = "1.99.0"
profile = "minimal"
components = ["clippy", "rustfmt"]'
  printf '%s\n' "$ours" >"$T/tree/rust-toolchain.toml"
  files=("$T/tree/Cargo.toml" "$T/tree/rust-toolchain.toml" "$T/tree/crates/rbx-sdk/src/version.rs")

  # Upstream's own comments, a comment after a value and other spacing: the same settings.
  tc_tag tc-reformatted <<'EOF'
[toolchain]
# Upstream's comment, which ours replaces.
channel="1.101.0"   # the new pin
profile =   "minimal"
  components = ["clippy", "rustfmt"] # lints and format
EOF
  pin_tc tc-reformatted
  eq "$RC" 0 "same settings, other comments and spacing: $OUT"
  eq "$(cat "$T/tree/rust-toolchain.toml")" "${ours/\"1.99.0\"/\"1.101.0\"}" "only the channel line changed"
  eq "$(grep -c 'tag = "tc-reformatted"' "$T/tree/Cargo.toml")" 4 "the pin moved with it"

  # A setting upstream changed, dropped or added: refused, nothing written.
  tc_tag tc-components <<'EOF'
[toolchain]
channel = "1.102.0"
profile = "minimal"
components = ["clippy", "rustfmt", "rust-src"]
EOF
  tc_tag tc-no-profile <<'EOF'
[toolchain]
channel = "1.102.0"
components = ["clippy", "rustfmt"]
EOF
  tc_tag tc-targets <<'EOF'
[toolchain]
channel = "1.102.0"
profile = "minimal"
components = ["clippy", "rustfmt"]
targets = ["aarch64-apple-darwin"]
EOF
  before=$(cat "${files[@]}")
  pin_tc tc-components
  if [ "$RC" -ne 0 ]; then pass; else fail "a changed components line must stop the rewrite"; fi
  has "$OUT" "at tc-components differs from ours beyond the channel" "the refusal says why"
  has "$OUT" "a person decides" "and who decides"
  has "$OUT" '^-components = \["clippy", "rustfmt"]$' "the difference shows ours"
  has "$OUT" '^+components = \["clippy", "rustfmt", "rust-src"]$' "and upstream's"
  eq "$(cat "${files[@]}")" "$before" "nothing written (components)"
  pin_tc tc-no-profile
  if [ "$RC" -ne 0 ]; then pass; else fail "a dropped profile line must stop the rewrite"; fi
  has "$OUT" '^-profile = "minimal"$' "the dropped line is shown"
  eq "$(cat "${files[@]}")" "$before" "nothing written (profile)"
  pin_tc tc-targets
  if [ "$RC" -ne 0 ]; then pass; else fail "an added targets line must stop the rewrite"; fi
  has "$OUT" '^+targets = \["aarch64-apple-darwin"]$' "the added line is shown"
  eq "$(cat "${files[@]}")" "$before" "nothing written (targets)"

  # No channel line, or two, in upstream's file or in ours: refused.
  printf '[toolchain]\nprofile = "minimal"\ncomponents = ["clippy", "rustfmt"]\n' | tc_tag tc-no-channel
  printf '[toolchain]\nchannel = "1.102.0"\nchannel = "1.103.0"\nprofile = "minimal"\ncomponents = ["clippy", "rustfmt"]\n' |
    tc_tag tc-two-channels
  pin_tc tc-no-channel
  if [ "$RC" -ne 0 ]; then pass; else fail "upstream without a channel line must stop the rewrite"; fi
  has "$OUT" "upstream's rust-toolchain.toml at tc-no-channel has 0 channel" "a missing channel is named"
  eq "$(cat "${files[@]}")" "$before" "nothing written (no channel upstream)"
  pin_tc tc-two-channels
  if [ "$RC" -ne 0 ]; then pass; else fail "upstream with two channel lines must stop the rewrite"; fi
  has "$OUT" "at tc-two-channels has 2 channel" "two channels are named"
  eq "$(cat "${files[@]}")" "$before" "nothing written (two channels upstream)"
  sed -i '/^channel/d' "$T/tree/rust-toolchain.toml"
  before=$(cat "${files[@]}")
  pin_tc tc-reformatted
  if [ "$RC" -ne 0 ]; then pass; else fail "ours without a channel line must stop the rewrite"; fi
  has "$OUT" "our rust-toolchain.toml has 0 channel" "our missing channel is named"
  eq "$(cat "${files[@]}")" "$before" "nothing written (no channel in ours)"
}

case_verdict_mapping() {
  c=triode-v1.12.0
  s=$(usha $c)
  base="$s@1.99.0"
  # CLEAN
  clear_cache
  canary --only $c
  eq "$RC" 0 "CLEAN -> 0"
  has "$(report)" "$c .* CLEAN" "CLEAN reported"
  # CHANGED (same toolchain: cause code)
  clear_cache
  setrc "compare.$base" 10
  canary --only $c
  eq "$RC" 10 "CHANGED -> 10"
  has "$(report)" "CHANGED (code)" "same toolchain -> code"
  rm -f "$T/ctl/compare.$base"
  # configuration from compare
  clear_cache
  setrc "compare.$base" 30
  canary --only $c
  eq "$RC" 30 "compare 30 -> 30"
  rm -f "$T/ctl/compare.$base"
  # crash
  clear_cache
  setrc "compare.$base" 101
  canary --only $c
  eq "$RC" 20 "compare crash -> BROKEN 20"
  has "$(report)" "BROKEN" "BROKEN reported"
  rm -f "$T/ctl/compare.$base"
  # resolve failure
  clear_cache
  setrc "update.$s" 1
  canary --only $c
  eq "$RC" 20 "resolve failure -> 20"
  has "$(report)" "dependency resolution failed" "resolve cause"
  rm -f "$T/ctl/update.$s"
  # test failure
  clear_cache
  setrc "test.$s" 1
  canary --only $c
  eq "$RC" 20 "test failure -> 20"
  rm -f "$T/ctl/test.$s"
  # worst wins across candidates
  clear_cache
  setrc "compare.$base" 10
  setrc "compare.$(usha v1.12.0)@1.100.0" 101
  canary
  eq "$RC" 20 "BROKEN beats CHANGED"
}

case_control_failure() {
  setrc "compare.v1.11.0@1.99.0" 10
  canary
  eq "$RC" 30 "control not clean -> 30"
  has "$OUT" "baseline stale or golden setup broken" "message"
  eq "$(calls 'cargo update')" 0 "no candidate was built"
  eq "$(mails)" 0 "no mail on configuration errors"
  rm -f "$T/ctl/compare.v1.11.0@1.99.0"
  rm -rf "$T/golden/baselines"
  canary
  eq "$RC" 30 "missing baseline -> 30"
}

case_advisory_never_sets_exit() {
  setrc "compare.$(usha dev)@1.99.0" 10
  setrc "compare.$(usha triode-v0.1.0)@1.99.0" 101
  canary
  eq "$RC" 0 "advisory CHANGED and BROKEN leave the exit at 0"
  has "$(report)" "dev .* CHANGED .*(advisory)" "dev advisory CHANGED reported"
  eq "$(mails)" 1 "advisory verdicts are mailed"
  has "$(cat "$T"/ctl/mail/mail-0.txt)" "advisory" "mail says advisory"
}

dev_commit() { # <name>: a new upstream dev commit, pushed
  git -C "$T/upwork" checkout -q devb
  mkc "$T/upwork" 1.99.0 "$1"
  git -C "$T/upwork" push -q -f "$T/up.git" devb:dev
  git -C "$T/upwork" checkout -q main
}

case_dev_mails_on_verdict_change_only() {
  setrc "compare.$(usha dev)@1.99.0" 10
  canary
  has "$(report)" "dev .* CHANGED" "first dev verdict reported"
  eq "$(mails)" 1 "first-ever dev CHANGED mails"
  # same verdict on a new sha: reported, no mail
  dev_commit d2
  setrc "compare.$(usha dev)@1.99.0" 10
  canary
  has "$(report)" "dev .* CHANGED" "new dev sha reported"
  hasnt "$(report)" "dev .*\[cached\]" "it was really tested"
  eq "$(mails)" 1 "same dev verdict on a new sha: no mail"
  # a different verdict mails once
  dev_commit d3
  setrc "compare.$(usha dev)@1.99.0" 101
  canary
  eq "$(mails)" 2 "CHANGED -> BROKEN mails"
  dev_commit d4
  canary
  has "$(report)" "dev .* CLEAN" "dev CLEAN reported"
  eq "$(mails)" 3 "BROKEN -> CLEAN mails"
  dev_commit d5
  canary
  eq "$(mails)" 3 "CLEAN -> CLEAN: no mail"
  eq "$(cat "$T/state/canary/dev-last")" CLEAN "last dev verdict kept"
}

case_dev_recovery_mail_is_retried() {
  setrc "compare.$(usha dev)@1.99.0" 10
  canary
  eq "$(mails)" 1 "dev CHANGED mailed"
  dev_commit d2
  setrc sendmail_rc 1
  canary
  eq "$RC" 30 "failed mail exits 30"
  eq "$(cat "$T/state/canary/dev-last")" CHANGED "dev-last not advanced by a failed mail"
  rm -f "$T/ctl/sendmail_rc"
  canary
  eq "$RC" 0 "retried"
  has "$(report)" "dev .* CLEAN .*\[cached\]" "the retry is a cache hit"
  eq "$(mails)" 3 "recovery mail attempted twice, sent once"
  has "$(cat "$T"/ctl/mail/mail-2.txt)" "dev [0-9a-f]\{12\} CLEAN" "recovery mail names dev"
  eq "$(cat "$T/state/canary/dev-last")" CLEAN "dev-last advanced after the send"
  canary
  eq "$(mails)" 3 "no further mail"
}

case_dev_first_clean_is_silent() {
  seed_clean_mailed
  canary
  eq "$RC" 0 "clean"
  eq "$(mails)" 0 "first-ever dev CLEAN sends nothing"
  eq "$(cat "$T/state/canary/dev-last")" CLEAN "recorded"
}

case_dev_last_wins_over_the_cache() {
  mkdir -p "$T/state/canary"
  printf 'k\tCHANGED\tcode\tdev\n' >"$T/state/canary/verdicts.tsv"
  echo CLEAN >"$T/state/canary/dev-last"
  setrc "compare.$(usha dev)@1.99.0" 10
  canary
  eq "$(mails)" 1 "dev-last CLEAN, now CHANGED: mailed although the cache says CHANGED"
}

case_only_dev_follows_devs_own_rule() {
  setrc "compare.$(usha dev)@1.99.0" 10
  canary --only dev
  eq "$RC" 10 "--only dev is not advisory"
  hasnt "$(report)" "advisory" "nor labelled advisory"
  eq "$(mails)" 1 "a first-ever dev CHANGED mails"
  eq "$(cat "$T/state/canary/dev-last")" CHANGED "--only dev writes dev-last"
}

case_only_dev_is_the_branch_even_with_a_tag_named_dev() {
  local branch
  branch=$(usha refs/heads/dev)
  git -C "$T/up.git" tag dev "$(usha v1.12.0)"
  setrc "compare.$branch@1.99.0" 10
  canary --only dev
  eq "$RC" 10 "the dev branch was tested (CHANGED), not the tag (CLEAN)"
  has "$(report)" "^dev ${branch:0:12} CHANGED" "the report names the branch's commit"
  eq "$(cat "$T/state/canary/dev-last")" CHANGED "dev's own record"
}

case_only_dev_reads_and_writes_dev_last_not_mailed_tsv() {
  seed_clean_mailed
  mkdir -p "$T/state/canary"
  echo CHANGED >"$T/state/canary/dev-last"
  setrc "compare.$(usha dev)@1.99.0" 10
  canary --only dev
  eq "$RC" 10 "dev CHANGED"
  eq "$(mails)" 0 "same verdict as dev-last: no mail (the release rule would mail it)"
  dev_commit d2
  canary --only dev
  eq "$RC" 0 "dev CLEAN"
  eq "$(mails)" 1 "CHANGED -> CLEAN mails, by dev's rule"
  eq "$(cat "$T/state/canary/dev-last")" CLEAN "dev-last advanced after the send"
  if [ -f "$T/state/canary/mailed.tsv" ]; then pass; else fail "mailed.tsv exists"; fi
  hasnt "$(cat "$T/state/canary/mailed.tsv")" "^dev	" "no dev line in mailed.tsv"
  # The nightly reads the same record: dev has nothing new to mail.
  canary
  has "$(report)" "dev .* CLEAN .*\[cached\]" "the nightly sees dev's cached verdict"
  eq "$(mails)" 1 "no dev mail from the nightly"
  hasnt "$(cat "$T/state/canary/mailed.tsv")" "^dev	" "still no dev line"
}

case_tag_mails_while_dev_stays_quiet() {
  mkdir -p "$T/state/canary"
  echo CHANGED >"$T/state/canary/dev-last"
  setrc "compare.$(usha dev)@1.99.0" 10
  setrc "compare.$(usha v1.12.0)@1.100.0" 10
  canary
  eq "$RC" 10 "tag CHANGED"
  eq "$(mails)" 1 "one mail"
  has "$(cat "$T"/ctl/mail/mail-0.txt)" "v1.12.0 [0-9a-f]\{12\} CHANGED" "mail names the tag"
  hasnt "$(cat "$T"/ctl/mail/mail-0.txt)" "dev [0-9a-f]\{12\} " "dev stays out of the mail"
  has "$(report)" "dev .* CHANGED" "dev still in the report"
}

case_clean_stable_tag_mails_once() {
  canary --only v1.12.0
  eq "$RC" 0 "CLEAN exits 0"
  eq "$(mails)" 1 "first CLEAN on a new v* tag mails"
  m=$(cat "$T"/ctl/mail/mail-0.txt)
  has "$m" "^Subject: rbx-sdk canary: upstream v1.12.0 tested CLEAN, ready to adopt" "subject names the tag"
  has "$m" "v1.12.0 [0-9a-f]\{12\} CLEAN" "mail carries the report line"
  has "$m" "scripts/bump-upstream.sh v1.12.0" "mail carries the adoption hint"
  canary --only v1.12.0
  has "$(report)" "v1.12.0 .* CLEAN .*\[cached\]" "second run is a cache hit"
  eq "$(mails)" 1 "cache hit does not mail again"
  # an SDK change re-tests the tag; same verdict, same tag: no mail
  sdk_change
  canary --only v1.12.0
  hasnt "$(report)" "v1.12.0 .*\[cached\]" "really re-tested"
  eq "$(mails)" 1 "re-test with the same verdict does not mail"
}

case_clean_mail_failure_is_retried() {
  setrc sendmail_rc 1
  canary --only v1.12.0
  eq "$RC" 30 "failed mail exits 30"
  if grep -q '^v1.12.0' "$T/state/canary/clean-mailed.tsv"; then fail "mailed recorded after a failed send"; else pass; fi
  rm -f "$T/ctl/sendmail_rc"
  canary --only v1.12.0
  eq "$RC" 0 "retry succeeds"
  has "$(report)" "v1.12.0 .* CLEAN .*\[cached\]" "the retry is a cache hit"
  eq "$(mails)" 2 "mail attempted twice"
  canary --only v1.12.0
  eq "$(mails)" 2 "no mail once recorded"
}

case_clean_after_changed_mails() {
  clear_cache
  setrc "compare.$(usha v1.12.0)@1.100.0" 10
  canary --only v1.12.0
  eq "$RC" 10 "CHANGED"
  eq "$(mails)" 1 "CHANGED mails"
  hasnt "$(cat "$T"/ctl/mail/mail-0.txt)" "ready to adopt" "CHANGED mail is the usual one"
  rm -f "$T/ctl/compare.$(usha v1.12.0)@1.100.0"
  sdk_change
  canary --only v1.12.0
  eq "$RC" 0 "now CLEAN"
  eq "$(mails)" 2 "CHANGED -> CLEAN on the same tag mails"
  has "$(cat "$T"/ctl/mail/mail-1.txt)" "ready to adopt" "adoption mail"
}

case_changed_mailed_once_per_verdict() {
  seed_clean_mailed
  v=$(usha v1.12.0)
  setrc "compare.$v@1.100.0" 10
  canary --only v1.12.0
  eq "$RC" 10 "CHANGED"
  eq "$(mails)" 1 "CHANGED mails"
  eq "$(grep -c "^v1.12.0	$v	CHANGED$" "$T/state/canary/mailed.tsv")" 1 "record written after the send"
  # an SDK code change re-tests; the same verdict is not mailed again
  sdk_change
  canary --only v1.12.0
  hasnt "$(report)" "v1.12.0 .*\[cached\]" "really re-tested"
  eq "$(mails)" 1 "same verdict after an SDK change: no mail"
  # another verdict mails
  setrc "compare.$v@1.100.0" 101
  sdk_change
  canary --only v1.12.0
  eq "$RC" 20 "BROKEN"
  eq "$(mails)" 2 "CHANGED -> BROKEN mails"
  sdk_change
  canary --only v1.12.0
  eq "$(mails)" 2 "BROKEN again: no mail"
  # a moved tag is a new candidate: same verdict, new commit, mails
  git -C "$T/upwork" tag -f v1.12.0 "$(git -C "$T/upwork" rev-parse triodeb)" >/dev/null
  git -C "$T/upwork" push -q -f "$T/up.git" v1.12.0
  rm -rf "$T/cache/upstream.git"
  git clone -q --mirror "$T/up.git" "$T/cache/upstream.git"
  setrc "compare.$(usha v1.12.0)@1.99.0" 101
  canary --no-sync --only v1.12.0
  eq "$(mails)" 3 "moved tag with the same verdict mails"
}

case_changed_lost_mail_is_retried() {
  seed_clean_mailed
  v=$(usha v1.12.0)
  setrc "compare.$v@1.100.0" 10
  setrc sendmail_rc 1
  canary --only v1.12.0
  eq "$RC" 30 "failed mail exits 30"
  eq "$(wc -l <"$T/state/canary/mailed.tsv")" 0 "nothing recorded after a failed send"
  rm -f "$T/ctl/sendmail_rc"
  canary --only v1.12.0
  eq "$RC" 10 "retry"
  eq "$(mails)" 2 "mail attempted twice"
  canary --only v1.12.0
  eq "$(mails)" 2 "no mail once recorded"
}

case_advisory_triode_changed_mailed_once() {
  seed_clean_mailed
  setrc "compare.$(usha triode-v1.12.0)@1.99.0" 10
  canary --only triode-v1.12.0
  eq "$(mails)" 1 "triode CHANGED mails"
  sdk_change
  canary --only triode-v1.12.0
  eq "$(mails)" 1 "triode: same verdict after an SDK change, no mail"
}

case_changed_then_clean_mails_once_each() {
  v=$(usha v1.12.0)
  setrc "compare.$v@1.100.0" 10
  canary --only v1.12.0
  eq "$(mails)" 1 "CHANGED mails"
  rm -f "$T/ctl/compare.$v@1.100.0"
  sdk_change
  canary --only v1.12.0
  eq "$(mails)" 2 "CLEAN after CHANGED: exactly one adoption mail"
  has "$(cat "$T"/ctl/mail/mail-1.txt)" "ready to adopt" "adoption mail"
  setrc "compare.$v@1.100.0" 10
  sdk_change
  canary --only v1.12.0
  eq "$(mails)" 3 "CHANGED again after CLEAN mails"
}

case_upgrade_seeds_mailed_record() {
  v=$(usha v1.12.0)
  mkdir -p "$T/state/canary"
  printf 'oldkey\tCHANGED\tcode\tv1.12.0\noldkey2\tCLEAN\t\tv1.11.0\n' >"$T/state/canary/verdicts.tsv"
  printf 'v1.12.0\tseeded\n' >"$T/state/canary/clean-mailed.tsv"
  setrc "compare.$v@1.100.0" 10
  canary --only v1.12.0
  eq "$RC" 10 "CHANGED"
  hasnt "$(report)" "\[cached\]" "old keys miss: re-tested once"
  eq "$(mails)" 0 "first run after the upgrade mails nothing old"
  eq "$(grep -c '^v1.12.0	' "$T/state/canary/mailed.tsv")" 1 "seeded record"
}

# A target dir above RBX_CANARY_MAX_TARGET_GB is removed whole; one below it, or
# a symlink, stays. 0.001 GB is about 1 MiB.
canary_capped() { run env RBX_CANARY_MAX_TARGET_GB=0.001 RBX_CANARY_KEEP_TARGETS=50 "$T/sdk/scripts/canary.sh" "$@"; }
mk_target() { # <name> <KiB>
  mkdir -p "$T/cache/canary/target-$1/deep"
  dd if=/dev/zero of="$T/cache/canary/target-$1/deep/f.bin" bs=1024 count="$2" 2>/dev/null
}
case_canary_caps_target_dirs() {
  seed_clean_mailed
  mk_target big 2048
  mk_target small 16
  mkdir -p "$T/outside"
  dd if=/dev/zero of="$T/outside/f.bin" bs=1024 count=2048 2>/dev/null
  ln -s "$T/outside" "$T/cache/canary/target-link"
  canary_capped --only v1.12.0
  eq "$RC" 0 "run exit: $OUT"
  absent "$T/cache/canary/target-big" "a dir over the cap is removed at the start"
  present "$T/cache/canary/target-small" "a dir under the cap is kept"
  present "$T/cache/canary/target-link" "a symlink is not followed or removed"
  present "$T/outside/f.bin" "what a symlink points at is untouched"
  has "$OUT" "removing .*target-big" "the removal is logged"
}

case_canary_caps_target_dir_that_grew_in_the_run() {
  seed_clean_mailed
  echo 4096 >"$T/ctl/cargo_grow"
  canary_capped --only v1.12.0
  eq "$RC" 0 "run exit: $OUT"
  eq "$(find "$T/cache/canary" -maxdepth 1 -name 'target-*' | wc -l)" 0 "the dir the run grew past the cap is removed on exit"
  run env RBX_CANARY_MAX_TARGET_GB=lots "$T/sdk/scripts/canary.sh" --only v1.12.0
  eq "$RC" 30 "a non-number cap is a configuration error"
}

case_canary_signal_skips_the_cap() {
  seed_clean_mailed
  echo 4096 >"$T/ctl/cargo_grow"
  echo 30 >"$T/ctl/compare_sleep"
  : >"$T/ctl/calls.log"
  setsid env RBX_TEST=1 RBX_TEST_ROOT="$T" RBX_UPSTREAM_URL="file://$T/up.git"     RBX_SDK_URL="file://$T/github.com/deviationist/rbx-sdk.git" RBX_GH="$T/bin/gh"     RBX_MIRROR_URL="file://$T/mirror.git" RBX_CACHE_DIR="$T/cache" RBX_STATE_DIR="$T/state"     RBX_SENDMAIL="$T/bin/sendmail" RBX_GOLDEN_DIR="$T/golden" RBX_STUB_CTL="$T/ctl"     RBX_CANARY_MAX_TARGET_GB=0.001 RBX_CANARY_KEEP_TARGETS=50     HOME="$T/home" PATH="$T/bin:$PATH" "$T/sdk/scripts/canary.sh" --only v1.12.0 >"$T/term.out" 2>&1 &
  local pid=$!
  for _ in $(seq 100); do
    grep -q 'compare' "$T/ctl/calls.log" && break
    sleep 0.1
  done
  kill -TERM -- "-$pid"
  wait "$pid" 2>/dev/null
  eq "$(find "$T/cache/canary" -name grown.bin | wc -l)" 1 "a signalled run leaves its over-cap target dir alone"
  rm -f "$T/ctl/compare_sleep"
}

case_docs_commit_hits_cache_code_commit_retests() {
  seed_clean_mailed
  canary --only v1.12.0
  eq "$(calls 'cargo update')" 1 "first run builds"
  docs_change
  canary --only v1.12.0
  has "$(report)" "v1.12.0 .* CLEAN .*\[cached\]" "docs-only commit: cache hit"
  eq "$(calls 'cargo update')" 1 "docs-only commit: no re-test"
  sdk_change
  canary --only v1.12.0
  hasnt "$(report)" "\[cached\]" "crates/ change: re-tested"
  eq "$(calls 'cargo update')" 2 "re-tested once"
  echo "# change" >>"$T/sdk/scripts/canary.sh"
  git -C "$T/sdk" commit -q -am "canary logic"
  canary --only v1.12.0
  eq "$(calls 'cargo update')" 3 "a canary logic change re-tests"
}

case_uncommitted_inputs_are_refused() {
  echo "// dirty" >>"$T/sdk/crates/rbx-sdk/src/version.rs"
  canary --only v1.12.0
  eq "$RC" 30 "uncommitted change in crates/ exits 30"
  has "$OUT" "uncommitted changes" "message"
  eq "$(calls 'cargo update')" 0 "nothing built"
  git -C "$T/sdk" checkout -q -- crates
  echo "x" >"$T/sdk/untracked.txt"
  canary --only v1.12.0
  eq "$RC" 0 "an untracked file elsewhere is fine"
}

git_status_fails() { # a git on PATH whose `status` fails, as in a broken checkout
  cat >"$T/bin/git" <<EOF
#!/usr/bin/env bash
args=("\$@")
[ "\${1:-}" != -C ] || set -- "\${@:3}"
if [ "\${1:-}" = status ]; then
  echo "fatal: status stub fails" >&2
  exit 128
fi
exec "$(command -v git)" "\${args[@]}"
EOF
  chmod +x "$T/bin/git"
}

case_failing_git_status_is_refused() {
  git_status_fails
  canary --only v1.12.0
  eq "$RC" 30 "a failing git status exits 30"
  has "$OUT" "ERROR: cannot check the canary's inputs .*git status failed .*(fatal: status stub fails)" "message, with git's reason"
  eq "$(grep -c "ERROR" <<<"$OUT")" 1 "one error line"
  hasnt "$OUT" "uncommitted changes in" "not reported as uncommitted changes"
  eq "$(calls 'cargo update')" 0 "nothing built"
  rm "$T/bin/git"
  canary --only v1.12.0
  eq "$RC" 0 "a working git status passes"
}

case_clean_triode_and_dev_stay_quiet() {
  canary --only triode-v1.12.0
  eq "$RC" 0 "triode CLEAN"
  eq "$(mails)" 0 "beta CLEAN does not mail"
  rm -f "$T/state/canary/clean-mailed.tsv"
  canary --only dev
  eq "$(mails)" 0 "dev CLEAN does not mail"
}

case_clean_and_changed_share_one_mail() {
  setrc "compare.$(usha triode-v1.12.0)@1.99.0" 10
  canary
  eq "$RC" 10 "CHANGED beta, CLEAN stable"
  eq "$(mails)" 1 "one mail"
  m=$(cat "$T"/ctl/mail/mail-0.txt)
  has "$m" "v1.12.0 [0-9a-f]\{12\} CLEAN" "lists the CLEAN tag"
  has "$m" "triode-v1.12.0 [0-9a-f]\{12\} CHANGED" "lists the CHANGED tag"
  has "$m" "scripts/bump-upstream.sh v1.12.0" "adoption hint for the CLEAN tag"
  hasnt "$m" "bump-upstream.sh triode" "no hint for the beta"
  has "$m" "^Subject: rbx-sdk canary: new verdicts" "mixed mail keeps the generic subject"
}

case_clean_mail_seeded_from_cache() {
  mkdir -p "$T/state/canary"
  printf 'k\tCLEAN\t\tv1.12.0\n' >"$T/state/canary/verdicts.tsv"
  canary --only v1.12.0
  eq "$RC" 0 "clean"
  eq "$(mails)" 0 "a CLEAN already in the cache is not mailed on upgrade"
}

case_fetch_failure_is_config_not_broken() {
  s=$(usha v1.12.0)
  setrc "fetch.$s" 1
  canary --only v1.12.0
  eq "$RC" 30 "a failed fetch is infrastructure"
  has "$(report)" "CONFIG (network error while fetching dependencies)" "reported as CONFIG"
  hasnt "$(report)" "BROKEN" "not BROKEN"
  eq "$(calls 'cargo test')" 0 "tests not run without their dependencies"
  eq "$(mails)" 0 "no mail"
  eq "$(grep -c "v1.12.0" "$T/state/canary/verdicts.tsv")" 0 "nothing cached for the candidate"
  eq "$(calls 'cargo fetch --locked')" 3 "control fetched once, the candidate's fetch tried twice"
  # next night, the network is back: tested for real
  rm -f "$T/ctl/fetch.$s"
  canary --only v1.12.0
  eq "$RC" 0 "retried and clean"
  has "$(report)" "v1.12.0 .* CLEAN" "verdict now computed"
}

case_control_fetch_failure_is_30() {
  setrc "fetch.v1.11.0" 1
  canary --only v1.12.0
  eq "$RC" 30 "control fetch failure -> 30"
  eq "$(calls 'cargo update')" 0 "no candidate built"
}

case_missing_rbxport_baseline_is_30() {
  rm "$T/golden/baselines/v1.11.0/rbxport.json"
  canary --only v1.12.0
  eq "$RC" 30 "rbxport.json missing -> 30"
}

case_dev_state_seeded_from_cache() {
  seed_clean_mailed
  s=$(usha dev)
  mkdir -p "$T/state/canary"
  printf 'k\tCHANGED\tcode\tdev\n' >"$T/state/canary/verdicts.tsv"
  setrc "compare.$s@1.99.0" 10
  canary
  eq "$(mails)" 0 "existing dev CHANGED in the cache is not mailed again"
  eq "$(cat "$T/state/canary/dev-last")" CHANGED "state file written"
}

case_cause_detection() {
  s=$(usha v1.12.0)
  # candidate on 1.100.0, pin on 1.99.0
  setrc "compare.$s@1.100.0" 10
  clear_cache
  canary --only v1.12.0
  has "$(report)" "CHANGED (code)" "pin on the new toolchain is clean -> code"
  has "$(cat "$T/ctl/calls.log")" "rustup toolchain install 1.100.0" "candidate toolchain installed"
  clear_cache
  setrc "compare.v1.11.0@1.100.0" 10
  canary --only v1.12.0
  has "$(report)" "CHANGED (toolchain)" "same drift without the new code -> toolchain"
  clear_cache
  setrc "compare.$s@1.100.0+file" 10
  canary --only v1.12.0
  has "$(report)" "CHANGED (code and toolchain)" "both"
  eq "$RC" 10 "exit 10"
}

case_cache_and_mail_once() {
  s=$(usha v1.12.0)
  setrc "compare.$s@1.100.0" 10
  canary --only v1.12.0
  eq "$RC" 10 "first run CHANGED"
  eq "$(mails)" 1 "one mail for a new CHANGED"
  n=$(calls 'cargo test')
  canary --only v1.12.0
  eq "$RC" 10 "cached CHANGED still exits 10"
  eq "$(calls 'cargo test')" "$n" "no rebuild on a cache hit"
  eq "$(mails)" 1 "no second mail for a cached verdict"
  has "$(report)" "\[cached\]" "report marks the cache hit"
  # a clean run sends nothing
  clear_cache
  rm -f "$T/ctl/compare.$s@1.100.0"
  canary --only v1.12.0
  eq "$RC" 0 "clean"
  eq "$(mails)" 2 "CHANGED -> CLEAN on the tag mails once more"
  # a changed baseline invalidates the cache
  echo '{"results":{"b":2}}' >"$T/golden/baselines/v1.11.0/default.json"
  n=$(calls 'cargo test')
  canary --only v1.12.0
  if [ "$(calls 'cargo test')" -gt "$n" ]; then pass; else fail "changed baseline must rebuild"; fi
}

case_rekordbox_tests_and_sets() {
  seed_clean_mailed
  s=$(usha v1.12.0)
  canary --only v1.12.0
  eq "$RC" 0 "clean"
  eq "$(calls 'cargo test --locked -p rbx-sdk |')" 1 "plain test run once"
  eq "$(calls 'cargo test --locked -p rbx-sdk --features rekordbox,test-support |')" 1 "rekordbox test run once"
  eq "$(calls 'cargo test --locked -p rbx-sdk --features rekordbox,test-support,write --lib --test write_access --test write_access_no_events --test edit_add ')" 1 "the write run once: the library, access and edit tests"
  eq "$(calls ' --test edit_upstream_pins --test edit_track --test edit_track_no_events --test edit_delete --test edit_delete_no_events --test schema_edit ')" 1 "the write run has the field edit and removal tests"
  eq "$(calls ' --test edit_my_tags --test edit_my_tags_no_events --test edit_playlist --test edit_playlist_no_events ')" 1 "the write run has the My Tag and playlist tests"
  eq "$(calls ' --test library_share_check --test library_artwork --test edit_artwork --test edit_artwork_no_events ')" 1 "the write run has the share guard, image check and artwork tests"
  eq "$(calls ' --test edit_reload --test edit_reload_no_events ')" 1 "the write run has the Reload Tag tests"
  eq "$(calls ' --test library_cues --test edit_cue --test edit_cue_no_events ')" 1 "the write run has the cue tests"
  eq "$(calls 'cargo test --locked -p rbx-sdk --features rekordbox,test-support,write --test usb_selection ')" 2 "the USB tests built once, then run once"
  eq "$(calls ' --test usb_reads --test usb_reads_no_events --no-run |')" 1 "built on their own first"
  eq "$(calls ' --test usb_export --test usb_export_refusals --test usb_export_no_events --test usb_upstream_pins --test usb_reads --test usb_reads_no_events |')" 1 "the USB run has the write and read tests"
  eq "$(wc -l <"$T/ctl/usb-env.log")" 2 "the build, then the run"
  eq "$(head -n1 "$T/ctl/usb-env.log" | grep -c "^empty=[a-z]* RBX_SDK_USB_TESTS= HOME=$T/home ")" 1 \
    "the build has the environment as it is (the canary's HOME, no gate)"
  eq "$(grep -c '^empty=yes RBX_SDK_USB_TESTS=1 HOME=.*/home\.[A-Za-z0-9]* XDG_CONFIG_HOME=.*/home\.[A-Za-z0-9]*/\.config$' "$T/ctl/usb-env.log")" 1 "with the gate on and HOME and XDG_CONFIG_HOME an empty folder"
  eq "$(calls 'compare set=')" 4 "default+rbxport compared for control and candidate"
  hasnt "$(cat "$T/ctl/calls.log")" "set=library" "no library compare without a baseline"
  # only the second test run fails
  clear_cache
  setrc "test_rk.$s" 1
  canary --only v1.12.0
  eq "$RC" 20 "rekordbox test failure is BROKEN"
  has "$(report)" "BROKEN (cargo test (rekordbox) failed)" "cause"
  has "$(cat "$T"/ctl/mail/mail-0.txt)" "tags::read::reads_title" "mail names the failing test"
  rm -f "$T/ctl/test_rk.$s"
  # only the write run fails
  clear_cache
  setrc "test_write.$s" 1
  canary --only v1.12.0
  eq "$RC" 20 "an edit test failure is BROKEN"
  has "$(report)" "BROKEN (cargo test (write: the library, access, edit and key-tag tests) failed)" "cause"
  rm -f "$T/ctl/test_write.$s"
  # library baseline present: a third compare per build
  clear_cache
  echo '{"results":{"l":1}}' >"$T/golden/baselines/v1.11.0/library.json"
  : >"$T/ctl/calls.log"
  canary --only v1.12.0
  eq "$RC" 0 "clean with three sets"
  eq "$(calls 'compare set=library')" 2 "library compared for control and candidate"
  eq "$(calls 'compare set=')" 6 "three compares per build"
  # CHANGED on the library set alone
  clear_cache
  setrc "compare.$s@1.100.0:library" 10
  canary --only v1.12.0
  eq "$RC" 10 "library-only CHANGED"
  has "$(report)" "CHANGED (code)" "cause found"
  rm -f "$T"/ctl/compare.*
  # cause detection runs over all present sets: drift on the library set
  # alone, with the pin on the candidate's toolchain, is toolchain
  clear_cache
  setrc "compare.$s@1.100.0:library" 10
  setrc "compare.v1.11.0@1.100.0:library" 10
  canary --only v1.12.0
  has "$(report)" "CHANGED (toolchain)" "pin-on-candidate library drift is read"
  rm -f "$T"/ctl/compare.*
  # the baseline hash covers library.json: a second run hits the cache
  clear_cache
  canary --only v1.12.0
  n=$(calls 'cargo test')
  canary --only v1.12.0
  eq "$(calls 'cargo test')" "$n" "second run hits the cache"
  # default.json missing -> 30
  rm "$T/golden/baselines/v1.11.0/default.json"
  clear_cache
  canary --only v1.12.0
  eq "$RC" 30 "default.json missing -> 30"
}

case_temp_trees_removed() {
  canary --only v1.12.0
  eq "$(find "$T/cache/tmp" -mindepth 1 -maxdepth 1 | wc -l)" 0 "no temp tree after success"
  clear_cache
  setrc "test.$(usha v1.12.0)" 1
  canary --only v1.12.0
  eq "$(find "$T/cache/tmp" -mindepth 1 -maxdepth 1 | wc -l)" 0 "no temp tree after failure"
  rm -f "$T/ctl/test.$(usha v1.12.0)"
  clear_cache
  echo 30 >"$T/ctl/compare_sleep"
  : >"$T/ctl/calls.log"
  setsid env RBX_TEST=1 RBX_TEST_ROOT="$T" RBX_UPSTREAM_URL="file://$T/up.git" \
    RBX_SDK_URL="file://$T/github.com/deviationist/rbx-sdk.git" RBX_GH="$T/bin/gh" \
    RBX_MIRROR_URL="file://$T/mirror.git" RBX_CACHE_DIR="$T/cache" RBX_STATE_DIR="$T/state" \
    RBX_SENDMAIL="$T/bin/sendmail" RBX_GOLDEN_DIR="$T/golden" RBX_STUB_CTL="$T/ctl" \
    HOME="$T/home" PATH="$T/bin:$PATH" "$T/sdk/scripts/canary.sh" --only v1.12.0 >"$T/term.out" 2>&1 &
  pid=$!
  for _ in $(seq 100); do
    grep -q 'compare' "$T/ctl/calls.log" && break
    sleep 0.1
  done
  eq "$(find "$T/cache/tmp" -mindepth 1 -maxdepth 1 | wc -l)" 1 "a temp tree exists while running"
  kill -TERM -- "-$pid"
  wait "$pid" 2>/dev/null
  eq "$(find "$T/cache/tmp" -mindepth 1 -maxdepth 1 | wc -l)" 0 "no temp tree after SIGTERM"
  rm -f "$T/ctl/compare_sleep"
}

case_lock_serialises() {
  mkdir -p "$T/cache"
  flock "$T/cache/lock" sleep 2 &
  holder=$!
  sleep 0.3
  envrun "$T/sdk/scripts/mirror-sync.sh" >"$T/lock.out" 2>&1 &
  waiter=$!
  sleep 1
  if kill -0 "$waiter" 2>/dev/null; then pass; else fail "second run should be waiting on the lock"; fi
  has "$(cat "$T/lock.out")" "waiting" "waiter says it waits"
  wait "$waiter"
  eq "$?" 0 "waiter finishes after the lock is free"
  wait "$holder" 2>/dev/null
}

case_bump() {
  # dirty tree
  : >"$T/sdk/stray.txt"
  run "$T/sdk/scripts/bump-upstream.sh" v1.12.0
  eq "$RC" 30 "dirty tree refused"
  rm -f "$T/sdk/stray.txt"
  # unknown tag
  run "$T/sdk/scripts/bump-upstream.sh" v9.9.9
  eq "$RC" 30 "tag missing upstream refused"
  # clean bump, no corpus
  run "$T/sdk/scripts/bump-upstream.sh" v1.12.0
  eq "$RC" 0 "bump exit: $OUT"
  eq "$(git -C "$T/sdk" rev-parse --abbrev-ref HEAD)" "chore/upstream-v1.12.0" "on the bump branch"
  eq "$(grep -c 'tag = "v1.12.0"' "$T/sdk/Cargo.toml")" 4 "all four pins rewritten by pin_rewrite"
  has "$(cat "$T/sdk/rust-toolchain.toml")" '^channel = "1.100.0"$' "the channel from upstream"
  has "$(cat "$T/sdk/rust-toolchain.toml")" "^# Ours: " "our comment kept"
  has "$(git -C "$T/sdk" log -1 --format=%s)" "bump upstream to v1.12.0" "commit message"
  eq "$(git -C "$T/sdk" status --porcelain | wc -l)" 0 "tree clean after the commit"
  has "$(cat "$T/ctl/calls.log")" "make check" "make check ran"
  has "$(cat "$T/ctl/calls.log")" "cargo update -p rbl-analysis" "cargo update ran"
  has "$(cat "$T/ctl/calls.log")" "features reference" "reference build ran"
  eq "$(calls 'compare')" 0 "no compare without a corpus"
  has "$OUT" "make release-tag" "the closing line names the next step"
  has "$OUT" "docs/releasing.md" "the closing line points at the procedure"
}

case_bump_failing_git_status_is_refused() {
  git_status_fails
  mkdir -p "$T/tmp"
  run env TMPDIR="$T/tmp" "$T/sdk/scripts/bump-upstream.sh" v1.12.0
  eq "$RC" 30 "a failing git status exits 30"
  eq "$(find "$T/tmp" -mindepth 1 | wc -l)" 0 "the temp file is removed"
  has "$OUT" "ERROR: cannot check that the working tree is clean: git status failed .*(fatal: status stub fails)" "message, with git's reason"
  eq "$(grep -c "ERROR" <<<"$OUT")" 1 "one error line"
  hasnt "$OUT" "is not clean" "not reported as a dirty tree"
  eq "$(wc -l <"$T/ctl/calls.log")" 0 "nothing ran (no cargo, no make)"
  eq "$(git -C "$T/mirror.git" for-each-ref | wc -l)" 0 "no mirror sync"
  eq "$(git -C "$T/sdk" rev-parse --abbrev-ref HEAD)" main "still on main"
  eq "$(git -C "$T/sdk" branch --list 'chore/*' | wc -l)" 0 "no bump branch"
  eq "$(git -C "$T/sdk" status --porcelain | wc -l)" 0 "tree untouched"
}

case_bump_changed() {
  echo '{}' >"$T/golden/corpus.json"
  setrc "compare.v1.12.0@1.100.0" 10
  run "$T/sdk/scripts/bump-upstream.sh" v1.12.0
  eq "$RC" 10 "CHANGED without --accept-changes exits 10"
  has "$(cat "$T/ctl/calls.log")" "compare --baseline v1.11.0" "compared against the old pin"
  eq "$(git -C "$T/sdk" rev-parse --abbrev-ref HEAD)" "chore/upstream-v1.12.0" "branch left for inspection"
  eq "$(calls 'baseline --force')" 0 "no baselines written"
  git -C "$T/sdk" checkout -q -f main
  git -C "$T/sdk" branch -q -D chore/upstream-v1.12.0
  run "$T/sdk/scripts/bump-upstream.sh" v1.12.0 --accept-changes
  eq "$RC" 0 "accepted bump exits 0: $OUT"
  has "$(cat "$T/ctl/calls.log")" "baseline --force" "baselines written when accepted"
}

case_run_scrubs_inherited_environment() {
  out=$(RBX_LOCK_HELD=1 RBX_CACHE_DIR=/nonexistent "$HERE/run.sh" lock_serialises 2>&1)
  has "$out" "0 failed" "run.sh ignores an inherited RBX_LOCK_HELD"
  hasnt "$out" "FAIL" "no failure with RBX_LOCK_HELD set"
}

case_mail_failure_is_retried() {
  s=$(usha v1.12.0)
  setrc "compare.$s@1.100.0" 10
  setrc sendmail_rc 1
  canary --only v1.12.0
  eq "$RC" 30 "a failed mail exits 30"
  has "$OUT" "sending mail failed" "logged"
  hasnt "$(cat "$T/state/canary/verdicts.tsv")" "$(usha v1.12.0 | cut -c1-8)" "no verdict line"
  eq "$(grep -c CHANGED "$T/state/canary/verdicts.tsv")" 0 "CHANGED not cached when the mail failed"
  rm -f "$T/ctl/sendmail_rc"
  canary --only v1.12.0
  eq "$RC" 10 "retried and mailed"
  eq "$(mails)" 2 "mail sent on the retry (the failed attempt was recorded too)"
  eq "$(grep -c CHANGED "$T/state/canary/verdicts.tsv")" 1 "cached after the mail went out"
  canary --only v1.12.0
  eq "$(mails)" 2 "no further mail"
}

case_infrastructure_failures_are_not_cached() {
  s=$(usha v1.12.0)
  setrc "update.$s" 1
  echo "error: failed to fetch into: /x/db" >"$T/ctl/update_msg"
  canary --only v1.12.0
  eq "$RC" 30 "network error while resolving -> 30"
  hasnt "$(cat "$T/state/canary/verdicts.tsv")" "v1.12.0" "not cached"
  eq "$(mails)" 0 "not mailed"
  eq "$(calls 'cargo update')" 2 "resolve tried twice"
  rm -f "$T/ctl/update.$s" "$T/ctl/update_msg"
  canary --only v1.12.0
  eq "$RC" 0 "retried and clean next run"
  # toolchain install failure
  clear_cache
  echo "1.99.0-x86_64-unknown-linux-gnu" >"$T/ctl/toolchains"
  cat >"$T/bin/rustup" <<'EOF'
#!/usr/bin/env bash
echo "rustup $*" >>"$RBX_STUB_CTL/calls.log"
if [ "$1 $2" = "toolchain list" ]; then cat "$RBX_STUB_CTL/toolchains"; fi
if [ "$1 $2" = "toolchain install" ]; then exit 1; fi
exit 0
EOF
  canary --only v1.12.0
  eq "$RC" 30 "toolchain install failure -> 30"
  hasnt "$(cat "$T/state/canary/verdicts.tsv")" "BROKEN" "not cached as BROKEN"
}

case_toolchain_name_is_exact() {
  # 1.100.0 is not installed; "1.100.01-..." must not count as a match.
  echo "1.100.01-x86_64-unknown-linux-gnu" >>"$T/ctl/toolchains"
  canary --only v1.12.0
  has "$(cat "$T/ctl/calls.log")" "rustup toolchain install 1.100.0" "a longer name is not a match"
}

case_only_pin_dies() {
  canary --only v1.11.0
  eq "$RC" 30 "--only <pin> exits 30"
  has "$OUT" "pin itself" "message"
}

case_tag_pattern() {
  git -C "$T/upwork" tag vnext main
  git -C "$T/upwork" tag v-old main
  git -C "$T/upwork" push -q "$T/up.git" vnext v-old
  canary
  hasnt "$(report)" "vnext" "vnext is not a version tag"
  hasnt "$(report)" "v-old" "v-old is not a version tag"
}

case_stale_temp_dirs_swept() {
  mkdir -p "$T/cache/tmp/canary.OLD" "$T/cache/tmp/canary.NEW" "$T/cache/tmp/other.OLD"
  touch -d '3 days ago' "$T/cache/tmp/canary.OLD" "$T/cache/tmp/other.OLD"
  canary --only v1.12.0
  if [ -e "$T/cache/tmp/canary.OLD" ]; then fail "stale canary dir not swept"; else pass; fi
  if [ -e "$T/cache/tmp/canary.NEW" ]; then pass; else fail "fresh dir must stay"; fi
  if [ -e "$T/cache/tmp/other.OLD" ]; then pass; else fail "only canary.* dirs are swept"; fi
}

case_sync_failure_mails() {
  run env RBX_MIRROR_URL="file://$T/nope.git" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "unreachable mirror -> 30"
  eq "$(mails)" 1 "mailed"
  has "$(cat "$T/ctl/mail/mail-0.txt")" "mirror sync failed" "subject"
}

case_bump_failure_undoes() {
  setrc make_rc 1
  run "$T/sdk/scripts/bump-upstream.sh" v1.12.0
  if [ "$RC" -ne 0 ]; then pass; else fail "bump must fail when make check fails"; fi
  eq "$(git -C "$T/sdk" rev-parse --abbrev-ref HEAD)" main "back on the original branch"
  eq "$(git -C "$T/sdk" branch --list 'chore/*' | wc -l)" 0 "bump branch deleted"
  eq "$(git -C "$T/sdk" status --porcelain | wc -l)" 0 "tree clean again"
  has "$(cat "$T/sdk/rust-toolchain.toml")" "1.99.0" "toolchain file restored"
  has "$(cat "$T/ctl/calls.log")" "lockheld=unset" "make check runs without RBX_LOCK_HELD"
}

case_guard() {
  run env RBX_UPSTREAM_URL=https://example.invalid/x.git "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "non-file URL refused"
  has "$OUT" "test guard" "guard says why"
  run env RBX_MIRROR_URL=ssh://git@example.invalid/x.git "$T/sdk/scripts/canary.sh"
  eq "$RC" 30 "non-file mirror refused"
  run env RBX_SENDMAIL=/usr/sbin/sendmail "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "sendmail outside the temp root refused"
  has "$OUT" "RBX_SENDMAIL" "guard names the variable"
  run env RBX_SDK_URL=ssh://git@github.com/deviationist/rbx-sdk.git "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "non-file SDK URL refused"
  has "$OUT" "RBX_SDK_URL" "guard names RBX_SDK_URL"
  run env RBX_GH=/usr/bin/gh "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "gh outside the temp root refused"
  has "$OUT" "RBX_GH" "guard names RBX_GH"
  printf '# name base url\nrb-cli main ssh://git@github.com/deviationist/rb-cli.git\n' >"$T/registry.txt"
  run env RBX_CONSUMERS_FILE="$T/registry.txt" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "a real registry URL is refused in test mode"
  has "$OUT" "registry URL" "guard says why"
  printf '# name base url\nrb-cli main file://%s/github.com/deviationist/rb-cli.git\n' "$T" >"$T/registry.txt"
  run env RBX_CONSUMERS_FILE="$T/registry.txt" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 0 "a file:// registry under the test root passes"
  hasnt "$OUT" "test guard" "no guard message for a good registry"
  printf 'rb-cli main ssh://git@github.com/deviationist/rb-cli.git' >"$T/registry.txt"
  run env RBX_CONSUMERS_FILE="$T/registry.txt" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "an unterminated last registry line is checked too"
  has "$OUT" "registry URL" "the unterminated line is named a bad URL"
  run env RBX_GH="$T/bin/../bin/gh" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "RBX_GH with /../ is refused"
  has "$OUT" "/../" "guard names the /../ rule for RBX_GH"
  run env RBX_SENDMAIL="$T/bin/../bin/sendmail" "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "RBX_SENDMAIL with /../ is refused"
  has "$OUT" "/../" "guard names the /../ rule for RBX_SENDMAIL"
}

# ---- lib/remote.sh ----------------------------------------------------------

# rsh <bash code>: run it with common.sh and remote.sh sourced, in test mode.
rsh() { run bash -c ". '$T/sdk/scripts/lib/common.sh'; . '$T/sdk/scripts/lib/remote.sh'; $1"; }
# rsh_live <bash code>: the same outside test mode (real URL forms).
rsh_live() { run env RBX_TEST=0 bash -c ". '$T/sdk/scripts/lib/common.sh'; . '$T/sdk/scripts/lib/remote.sh'; $1"; }

case_remote_github_slug() {
  rsh_live "github_slug git@github.com:deviationist/rb-cli.git"
  eq "$RC.$OUT" "0.deviationist/rb-cli" "scp-style URL"
  rsh_live "github_slug ssh://git@github.com/deviationist/rbx-sdk.git"
  eq "$RC.$OUT" "0.deviationist/rbx-sdk" "ssh:// URL"
  rsh_live "github_slug ssh://git@github.com/some-org/a.b_c-d.git"
  eq "$RC.$OUT" "0.some-org/a.b_c-d" "dots, dashes and underscores in the repo"
  local bad
  for bad in https://github.com/deviationist/rb-cli.git \
    ssh://git@example.test/deviationist/rb-cli.git \
    git@gitlab.com:deviationist/rb-cli.git \
    git@github.com:deviationist/rb-cli \
    git@github.com:deviationist/rb-cli.git.old \
    git@github.com:deviationist/a/b.git \
    ssh://git@github.com/deviationist/a/b.git \
    git@github.com:deviationist/.git \
    "file://$T/github.com/deviationist/rb-cli.git" ""; do
    rsh_live "github_slug '$bad'"
    if [ "$RC" -ne 0 ] && [ -z "$OUT" ]; then pass; else fail "github_slug must refuse '$bad' (rc $RC, out '$OUT')"; fi
  done
  rsh "github_slug 'file://$T/github.com/deviationist/forky.git'"
  eq "$RC.$OUT" "0.deviationist/forky" "test form"
  for bad in ssh://git@github.com/deviationist/rb-cli.git git@github.com:deviationist/rb-cli.git \
    "file://$T/other/deviationist/rb-cli.git" "file://$T/github.com/deviationist/a/b.git" \
    "file://$T/github.com/deviationist/rb-cli" https://github.com/deviationist/rb-cli.git; do
    rsh "github_slug '$bad'"
    if [ "$RC" -ne 0 ] && [ -z "$OUT" ]; then pass; else fail "test-mode github_slug must refuse '$bad' (rc $RC, out '$OUT')"; fi
  done
}

case_remote_semver_cmp() {
  local a b want
  while read -r a b want; do
    rsh "semver_cmp $a $b"
    eq "$RC.$OUT" "0.$want" "semver_cmp $a $b"
  done <<'EOF'
v0.6.0-rc.1 v0.6.0 -1
v0.6.0 v0.6.0-rc.1 1
v0.6.0 v0.10.0 -1
v0.10.0 v0.6.0 1
v0.6.0-rc.2 v0.6.0-rc.1 1
v0.6.0-rc.1 v0.6.0-rc.2 -1
v0.6.0-rc.10 v0.6.0-rc.2 1
v0.6.0-rc v0.6.0-rc.1 -1
v0.6.0-1 v0.6.0-rc -1
v0.6.0-alpha v0.6.0-beta -1
v1.0.0 v0.99.99 1
v0.5.0 v0.5.0 0
v0.5.0+build.1 v0.5.0 0
0.5.0 v0.5.0 0
EOF
  rsh "semver_cmp v1.0.0-RC.1 v1.0.0-rc.1"
  eq "$RC.$OUT" "0.-1" "uppercase sorts before lowercase, whatever the locale"
  rsh "semver_cmp v0.6 v0.6.0"
  eq "$RC" 2 "a value that is not semver returns 2"
  rsh "semver_cmp latest v0.6.0"
  eq "$RC" 2 "a word is not semver"
}

# A scratch clone of the fake SDK remote with one extra commit, for push tests.
remote_clone() {
  rsh "own_clone 'file://$T/github.com/deviationist/rbx-sdk.git' '$T/cache/consumers/x'"
  eq "$RC" 0 "own_clone: $OUT"
  git -C "$T/cache/consumers/x" checkout -q -B work origin/main
  echo extra >"$T/cache/consumers/x/extra.txt"
  git -C "$T/cache/consumers/x" add -A
  git -C "$T/cache/consumers/x" commit -q -m "extra"
  SHA=$(git -C "$T/cache/consumers/x" rev-parse HEAD)
  REMOTE="$T/github.com/deviationist/rbx-sdk.git"
}

case_remote_push_new_ref() {
  remote_clone
  local c="$T/cache/consumers/x" main_before refs_before
  main_before=$(git -C "$REMOTE" rev-parse refs/heads/main)
  refs_before=$(git -C "$REMOTE" for-each-ref)
  local ref
  for ref in refs/heads/main refs/heads/side refs/heads/feature refs/heads/chore/rbx-sdk-latest \
    refs/heads/chore/rbx-sdk-v0.5 refs/tags/foo refs/tags/v1 refs/tags/v0.7.0/x refs/remotes/origin/main; do
    rsh "push_new_ref '$c' $SHA $ref main"
    if [ "$RC" -ne 0 ]; then pass; else fail "push_new_ref must refuse $ref"; fi
  done
  eq "$(git -C "$REMOTE" for-each-ref)" "$refs_before" "refused refs change nothing"
  rsh "push_new_ref '$c' $SHA refs/heads/chore/rbx-sdk-v0.7.0 chore/rbx-sdk-v0.7.0"
  if [ "$RC" -ne 0 ]; then pass; else fail "a branch equal to the base is refused"; fi
  rsh "push_new_ref '$c' work refs/heads/chore/rbx-sdk-v0.7.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "a non-sha is refused"; fi
  eq "$(git -C "$REMOTE" for-each-ref)" "$refs_before" "still nothing changed"

  rsh "DRY_RUN=1 push_new_ref '$c' $SHA refs/heads/chore/rbx-sdk-v0.7.0 main"
  eq "$RC" 0 "dry run succeeds"
  has "$OUT" "dry run" "dry run says so"
  eq "$(git -C "$REMOTE" for-each-ref)" "$refs_before" "dry run pushes nothing"
  local dr
  for dr in true yes 2 ""; do
    rsh "DRY_RUN='$dr' push_new_ref '$c' $SHA refs/heads/chore/rbx-sdk-v0.7.0 main"
    if [ "$RC" -ne 0 ]; then pass; else fail "DRY_RUN='$dr' must be refused"; fi
  done
  eq "$(git -C "$REMOTE" for-each-ref)" "$refs_before" "a bad DRY_RUN pushes nothing"
  git clone -q "$REMOTE" "$T/plain-clone"
  git -C "$T/plain-clone" commit -q --allow-empty -m e
  rsh "push_new_ref '$T/plain-clone' $(git -C "$T/plain-clone" rev-parse HEAD) refs/heads/chore/rbx-sdk-v0.7.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "a folder that is not an own clone is refused"; fi
  has "$OUT" "own clone" "it says why"
  rsh "push_new_ref '$T/nowhere' $SHA refs/heads/chore/rbx-sdk-v0.7.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "a missing folder is refused"; fi
  eq "$(git -C "$REMOTE" for-each-ref)" "$refs_before" "refused folders push nothing"

  rsh "push_new_ref '$c' $SHA refs/heads/chore/rbx-sdk-v0.7.0 main"
  eq "$RC" 0 "a new branch is pushed: $OUT"
  eq "$(git -C "$REMOTE" rev-parse refs/heads/chore/rbx-sdk-v0.7.0)" "$SHA" "the branch holds the sha"
  eq "$(git -C "$REMOTE" rev-parse refs/heads/main)" "$main_before" "main unchanged"
  # the branch now exists: the lease rejects another push, even a fast-forward
  echo more >"$c/extra.txt"
  git -C "$c" commit -q -am more
  local sha2
  sha2=$(git -C "$c" rev-parse HEAD)
  rsh "push_new_ref '$c' $sha2 refs/heads/chore/rbx-sdk-v0.7.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "a push to an existing branch must fail"; fi
  eq "$(git -C "$REMOTE" rev-parse refs/heads/chore/rbx-sdk-v0.7.0)" "$SHA" "the existing branch is unchanged"
  # tags
  rsh "push_new_ref '$c' $SHA refs/tags/v0.7.0 main"
  eq "$RC" 0 "a new tag is pushed: $OUT"
  eq "$(git -C "$REMOTE" rev-parse 'refs/tags/v0.7.0^{commit}')" "$SHA" "the tag holds the sha"
  rsh "push_new_ref '$c' $sha2 refs/tags/v0.7.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "a push to an existing tag must fail"; fi
  eq "$(git -C "$REMOTE" rev-parse 'refs/tags/v0.7.0^{commit}')" "$SHA" "the existing tag is unchanged"
  rsh "push_new_ref '$c' $sha2 refs/tags/v0.4.0 main"
  if [ "$RC" -ne 0 ]; then pass; else fail "an existing annotated tag is not overwritten"; fi
  eq "$(git -C "$REMOTE" rev-parse refs/heads/main)" "$main_before" "main still unchanged"
}

case_remote_pre_push_hook_is_a_backstop() {
  remote_clone
  local c="$T/cache/consumers/x" main_before
  main_before=$(git -C "$REMOTE" rev-parse refs/heads/main)
  if [ -x "$c/.git/hooks/pre-push" ]; then pass; else fail "own_clone installs an executable pre-push hook"; fi
  if git -C "$c" push -q origin HEAD:refs/heads/main 2>/dev/null; then fail "the hook must reject HEAD:main"; else pass; fi
  if git -C "$c" push -q origin HEAD:refs/heads/feature 2>/dev/null; then fail "the hook must reject another branch"; else pass; fi
  if git -C "$c" push -q origin ':refs/heads/side' 2>/dev/null; then fail "the hook must reject a delete"; else pass; fi
  eq "$(git -C "$REMOTE" rev-parse refs/heads/main)" "$main_before" "main unchanged after hook rejections"
  if git -C "$c" push -q origin HEAD:refs/heads/chore/rbx-sdk-v0.7.1 2>/dev/null; then pass; else fail "the hook allows a chore/rbx-sdk-<tag> branch"; fi
  # --no-verify gets past the hook ...
  if git -C "$c" push -q --no-verify origin HEAD:refs/heads/main 2>/dev/null; then pass; else fail "--no-verify should skip the hook (documented backstop)"; fi
  eq "$(git -C "$REMOTE" rev-parse refs/heads/main)" "$SHA" "the hook alone did not hold"
  # ... but not past push_new_ref
  echo more >"$c/extra.txt"
  git -C "$c" commit -q -am more
  local sha2
  sha2=$(git -C "$c" rev-parse HEAD)
  rsh "push_new_ref '$c' $sha2 refs/heads/main main"
  if [ "$RC" -ne 0 ]; then pass; else fail "push_new_ref refuses main whatever the hook does"; fi
  eq "$(git -C "$REMOTE" rev-parse refs/heads/main)" "$SHA" "main unchanged by push_new_ref"
}

case_remote_own_clone() {
  local url="file://$T/github.com/deviationist/rbx-sdk.git" d="$T/cache/sdk.git"
  rsh "own_clone '$url' '$d' --bare"
  eq "$RC" 0 "bare clone: $OUT"
  eq "$(git -C "$d" rev-parse --is-bare-repository)" true "it is bare"
  if [ -f "$d/rbx-sdk-own-clone" ] && [ -x "$d/hooks/pre-push" ]; then pass; else fail "marker and hook in the bare clone"; fi
  # a new tag arrives with the next call; a moved tag is never forced
  git -C "$T/sdkwork" tag -a -m new v0.5.1 main
  git -C "$T/sdkwork" push -q "$url" v0.5.1
  rsh "own_clone '$url' '$d' --bare"
  eq "$RC" 0 "second call fetches"
  has "$(git -C "$d" tag)" "v0.5.1" "the new tag arrived"
  local before
  before=$(git -C "$d" rev-parse v0.4.0)
  git -C "$T/sdkwork" tag -f -a -m moved v0.4.0 main >/dev/null
  git -C "$T/sdkwork" push -q -f "$url" v0.4.0
  rsh "own_clone '$url' '$d' --bare"
  if [ "$RC" -ne 0 ]; then pass; else fail "a moved tag must make own_clone fail"; fi
  eq "$(git -C "$d" rev-parse v0.4.0)" "$before" "the local tag was not moved"
  # a folder without the marker is refused, and left alone
  git init -q "$T/cache/foreign"
  rsh "own_clone '$url' '$T/cache/foreign'"
  if [ "$RC" -ne 0 ]; then pass; else fail "a folder without the marker is refused"; fi
  has "$OUT" "marker" "it says why"
  eq "$(git -C "$T/cache/foreign" remote | wc -l | tr -d ' ')" 0 "the foreign folder was not touched"
  mkdir "$T/cache/plain"
  rsh "own_clone '$url' '$T/cache/plain'"
  if [ "$RC" -ne 0 ]; then pass; else fail "a plain folder is refused"; fi
  # atomic: a failed clone leaves neither the folder nor the temp folder
  rsh "own_clone 'file://$T/github.com/deviationist/missing.git' '$T/cache/consumers/z'"
  if [ "$RC" -ne 0 ]; then pass; else fail "cloning a missing repo fails"; fi
  if [ -e "$T/cache/consumers/z" ] || [ -e "$T/cache/consumers/z.tmp" ]; then fail "a failed clone leaves nothing behind"; else pass; fi
  # a leftover temp folder is removed first
  mkdir -p "$T/cache/consumers/w.tmp"
  : >"$T/cache/consumers/w.tmp/junk"
  rsh "own_clone '$url' '$T/cache/consumers/w'"
  eq "$RC" 0 "clone over a leftover temp folder: $OUT"
  if [ -e "$T/cache/consumers/w.tmp" ] || [ -e "$T/cache/consumers/w/junk" ]; then fail "the leftover was removed"; else pass; fi
  if [ -f "$T/cache/consumers/w/.git/rbx-sdk-own-clone" ]; then pass; else fail "the finished clone has its marker"; fi
  rsh "own_clone '$url' '$T/cache/consumers/y'"
  eq "$RC" 0 "non-bare clone: $OUT"
  eq "$(git -C "$T/cache/consumers/y" rev-parse --abbrev-ref HEAD)" main "it checks out main"
}

# ---- the fake gh --------------------------------------------------------------

case_fake_gh_surface() {
  local gh="$T/bin/gh" jq out
  jq=$(sed -n "s/^JQ='\\(.*\\)'\$/\\1/p" "$gh")
  if [ -n "$jq" ]; then pass; else fail "the fake gh holds the jq expression"; fi
  if grep -qF -- "$jq" "$SCRIPTS/../docs/releasing.md"; then pass; else fail "docs/releasing.md lists the exact --jq expression the fake implements"; fi
  local json=number,url,state,isDraft,headRefOid,mergeCommit,mergeable
  out=$("$gh" issue list --repo a/b 2>&1)
  eq "$?" 99 "an unknown command exits 99"
  out=$("$gh" pr list --repo a/b --head h --state all --json number --jq . 2>&1)
  eq "$?" 99 "pr list with other fields exits 99"
  out=$("$gh" pr list --repo a/b --head h --state all --json "$json" --jq "$jq" --limit 5 2>&1)
  eq "$?" 99 "an unknown flag exits 99"
  out=$("$gh" pr list --head h --state all --json "$json" --jq "$jq" 2>&1)
  eq "$?" 99 "a call without --repo exits 99"
  out=$("$gh" pr merge --repo a/b 1 2>&1)
  eq "$?" 99 "pr merge exits 99"
  out=$("$gh" pr create --repo a/b --base main --head h 2>&1)
  eq "$?" 99 "pr create without title and body exits 99"
  hasnt "$(ls "$T/ctl/gh")" "pr\\." "nothing was created by the refused calls"
  # the supported calls
  out=$("$gh" pr list --repo a/b --head chore/rbx-sdk-v0.5.0 --state all --json "$json" --jq "$jq" 2>&1)
  eq "$?.$out" "0." "no PR: no output"
  gh_pr a/b chore/rbx-sdk-v0.5.0 7 OPEN true abc123 "" CONFLICTING
  out=$("$gh" pr list --repo a/b --head chore/rbx-sdk-v0.5.0 --state all --json "$json" --jq "$jq")
  eq "$out" "$(printf '7\thttps://github.example.test/a/b/pull/7\tOPEN\ttrue\tabc123\t\tCONFLICTING')" "an open PR as one TSV line"
  out=$("$gh" pr list --repo a/b --head chore/rbx-sdk-v0.5.0 --state merged --json "$json" --jq "$jq")
  eq "$out" "" "--state merged hides an open PR"
  gh_pr a/b chore/release-0.5.0 8 MERGED false def456 0123abc MERGEABLE
  out=$("$gh" pr list --repo a/b --head chore/release-0.5.0 --state merged --json "$json" --jq "$jq")
  has "$out" "MERGED.*0123abc" "a merged PR carries its merge commit"
  # pr create, and the switch that fails it once
  printf 'body\n' >"$T/body.md"
  gh_fail_create_once
  if "$gh" pr create --repo a/b --base main --head h2 --title t --body-file "$T/body.md" >/dev/null 2>&1; then
    fail "the switch makes pr create fail once"
  else pass; fi
  out=$("$gh" pr create --repo a/b --base main --head h2 --title t --body-file "$T/body.md" --draft)
  eq "$?" 0 "the next pr create works"
  has "$out" "^https://github.example.test/a/b/pull/1\$" "it prints the PR URL"
  has "$(cat "$T/ctl/gh/created.1")" "draft=1" "the draft flag is recorded"
  eq "$(cut -f3,4 "$T/ctl/gh/pr.a__b.h2")" "$(printf 'OPEN\ttrue')" "the new PR is open and a draft"
  has "$(cat "$T/ctl/calls.log")" "^gh pr create --repo a/b" "every call is logged"
}

# ---- make targets -------------------------------------------------------------

case_make_targets() {
  local out rc
  out=$(make -s -C "$SCRIPTS/.." release-tag 2>&1)
  rc=$?
  eq "$rc" 2 "release-tag without VERSION exits 2"
  has "$out" "usage: make release-tag VERSION=" "release-tag says how to call it"
  out=$(make -s -C "$SCRIPTS/.." bump-consumers 2>&1)
  rc=$?
  eq "$rc" 2 "bump-consumers without TAG exits 2"
  has "$out" "usage: make bump-consumers TAG=" "bump-consumers says how to call it"
  out=$(make -n -C "$SCRIPTS/.." release-tag VERSION=0.5.0 2>&1)
  has "$out" "scripts/release.sh --tag 0.5.0" "release-tag runs release.sh --tag"
  out=$(make -n -C "$SCRIPTS/.." bump-consumers TAG=v0.5.0 ARGS="--dry-run" 2>&1)
  has "$out" "scripts/bump-consumers.sh v0.5.0 --dry-run" "bump-consumers passes the tag and ARGS"
}

case_units() {
  d="$SCRIPTS/../deploy/systemd"
  has "$(cat "$d/rbx-sdk-nightly.service.in")" "SuccessExitStatus=10" "service tolerates exit 10"
  has "$(cat "$d/rbx-sdk-nightly.service.in")" "@CHECKOUT@/scripts/canary.sh" "service runs canary"
  has "$(cat "$d/rbx-sdk-nightly.timer.in")" "Europe/Oslo" "timer zone"
  has "$(cat "$d/rbx-sdk-nightly.timer.in")" "RandomizedDelaySec" "timer delay"
}

case_write_surface() {
  local g="$SCRIPTS/check-write-surface.py" r="$T/ws" out rc call
  mkdir -p "$r/crates/x/src/testing" "$r/crates/x/tests" "$r/scripts"
  printf '[package]\nname = "x"\n' >"$r/crates/x/Cargo.toml"
  printf '# none\n' >"$r/scripts/write-surface-allowlist.txt"
  ws() { "$g" --root "$r" 2>&1; }
  lib() { printf '%s\n' "$1" >"$r/crates/x/src/lib.rs"; }

  lib 'pub fn read() { let _ = std::fs::read("a"); }'
  out="$(ws)"; rc=$?
  eq "$rc" 0 "a read-only tree passes"

  # An added write call outside the allowlist fails and names the site.
  lib 'pub fn w() { std::fs::write("a", b"x").unwrap(); }'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "an added fs::write fails"
  has "$out" "crates/x/src/lib.rs:1: fs_write" "the site is named"
  has "$out" "reviewed entry" "the rule is stated"

  # Every kind of write call is caught (one rule each).
  while IFS= read -r call; do
    [ -n "$call" ] || continue
    lib "pub fn w() { $call; }"
    ws >/dev/null; rc=$?
    eq "$rc" 1 "caught: $call"
  done <<'EOF'
std::fs::File::create("a")
std::fs::File::options()
std::fs::OpenOptions::new().append(true)
std::fs::remove_file("a")
std::fs::remove_dir_all("a")
std::fs::create_dir_all("a")
std::fs::rename("a","b")
std::fs::rename::<&str,&str>("a","b")
std::fs::copy("a","b")
std::fs::hard_link("a","b")
std::os::unix::fs::symlink("a","b")
f.set_len(0)
std::fs::set_permissions("a",p)
std::fs::r#write("a", b"x")
std::fs::File::r#create("a")
rustix::fs::open("a", OFlags::WRONLY, m)
rustix::fs::openat(d, "a", OFlags::RDWR, m)
rustix::fs::open("a", OFlags::CREATE, m)
rustix::fs::open("a", OFlags::TRUNC, m)
rustix::fs::open("a", OFlags::APPEND, m)
libc::open(p, libc::O_WRONLY)
libc::write(fd, b, n)
rustix::io::pwrite(fd, b, 0)
rustix::fs::setxattr("a", "n", v, f)
rustix::fs::fsetxattr(fd, "n", v, f)
rustix::fs::removexattr("a", "n")
rustix::fs::chmodat(d, "a", m, f)
rustix::fs::fchmod(fd, m)
rustix::fs::linkat(d, "a", d, "b", f)
rustix::fs::symlinkat("a", d, "b")
rustix::fs::unlinkat(d, "a", f)
rustix::fs::renameat(d, "a", d, "b")
rustix::fs::fallocate(fd, m, 0, 1)
rustix::fs::ftruncate(fd, 0)
libc::unlink(p)
libc::ftruncate(fd, 0)
o.custom_flags(libc::O_SYNC)
f.write_all(b"x")
t.persist("a")
t.persist_noclobber("a")
t.keep()
c.open_with_flags(p, f)
c.execute("insert", [])
c.execute_batch("x")
x(OpenMode::ReadWrite)
x(ReadWrite)
x(OpenMode::from(1))
Writer::new()
rbl_db::fixture::build(d, s)
fixture :: build(d, s)
rbl_db::key_tag::write_key(p, "8A")
rbl_db::key_tag::swap_key(p, None, None)
key_tag :: swap_key(p, None, None)
rbx_sdk::write_key(p, "8A", &o)
rbx_sdk::tags::swap_key(p, None, None, &o)
write_key (p, "8A", &o)
swap_key::<&str>(p, None, None, &o)
include!("w.rs")
rbl_export::export_cancellable(d, t, p, m, &o, &mut f, &c)
rbl_export::export(d, t, p)
rbl_export :: recover(d)
rbl_export::verify(d)
rbl_export::add_in_place_to_playlist(d, t)
rbl_export::create_library(d)
rbl_export::copy_my_settings(d, s)
rbl_export::device_library::apply(d, f, &e)
device_library::write_grid(d, f, &g)
rbl_devices::eject::eject(p)
rbl_devices::format::format(p, l)
rbl_devices::settings::write(p, &s)
rbl_devices::settings::edit(p, f)
rbl_export::sync_record::write(d, &r)
manifest.save(d)
rbl_export::Manifest::save_at(d, p)
cache.prune(8)
cache.invalidate(p)
cache.with_converted(p, f, &mut g, &c)
rbl_export::cache::PreparationCache::original(&c, p)
rbl_export::device_library::grid_write_lease(d)
rbl_core::durable::read_lock(d)
rbl_core::durable::Publication::new(d, n)
rbl_core::durable::persist_new(a, b)
rbl_core::durable::remove_tree(p)
EOF

  # Aliases and re-exports of flagged items.
  while IFS= read -r call; do
    [ -n "$call" ] || continue
    lib "$call"
    ws >/dev/null; rc=$?
    eq "$rc" 1 "caught: $call"
  done <<'EOF'
use std::fs as f;
use std::fs::{self as f, File};
use std::fs::write as w;
use std::fs::rename as mv;
use std::fs::remove_file as rm;
use std::fs::copy as cp;
use std::fs::File as F;
use std::fs::OpenOptions as O;
use rbl_db::Writer as W;
use rbl_db::OpenMode as M;
use tempfile as t;
use rustix::fs as rf;
use std::fs::*;
use std::fs::{self, *};
use rbl_db::fixture::build as b;
use rbl_db::fixture::{build, Shape};
use rbl_db::key_tag::swap_key as s;
use rbl_db::key_tag::{swap_key, KeySwap};
use rbl_db::key_tag::{KeySwap, write_key};
use rbl_db::key_tag::*;
use rbl_db::key_tag::{self, *};
use rbl_db::key_tag as k;
use std::fs::{write, rename};
use std::fs::copy;
use rbl_export::{recover, Manifest};
use rbl_export::*;
use rbl_export as e;
use rbl_devices::settings::{write, DevSetting};
use rbl_devices::*;
use rbl_core::durable::{Publication, VolumeIdentity};
use rbl_core::durable::*;
use rbl_core::durable as d;
EOF

  # OpenMode::ReadOnly and an ordinary alias are fine.
  lib 'use rbl_index::SortColumn as C; use std::fmt::Write as _; pub fn r() { let _ = OpenMode::ReadOnly; let mut v = vec![1]; v.truncate(0); }'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "ReadOnly, harmless aliases and Vec::truncate pass"

  # Upstream's export reads are not writes.
  lib 'use rbl_export::{Manifest, ExportRoot}; use rbl_devices::settings::{DevSetting, KeyDisplay}; pub fn r(d: &std::path::Path) { let _ = rbl_export::verify_databases(d); let _ = rbl_export::recovery_pending(d); let _ = rbl_export::export_root_name_with(d, None); let _ = rbl_export::plan::preview; let _ = rbl_export::verification_failure; let _ = rbl_devices::list(); let _ = rbl_core::durable::try_read_lease(d); let _ = rbl_core::durable::VolumeIdentity::capture(d); let _ = rbl_export::sync_record::read(d); }'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "upstream's export reads pass"

  # Upstream's key-tag reader is not a write.
  lib 'use rbl_db::key_tag::{self, read_key, KeySwap, KeyTagError}; pub fn r(p: &std::path::Path) { let _ = key_tag::read_key(p); let _ = read_key(p); }'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "upstream's read_key and the key-tag types pass"

  # A key write's definition is not a call of one; a call next to it is.
  lib 'pub(crate) fn swap_key (p: &str) {}
pub fn
write_key(p: &str) {}'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "fn write_key and fn swap_key definitions pass"
  lib 'pub fn write_key(p: &str) { swap_key(p); }'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a call inside a key-write definition fails"
  has "$out" "key_write" "the rule is named"

  # The same calls in comments and strings are not calls.
  lib '// std::fs::write("a", b"x");
/* std::fs::remove_file("a") */
pub fn w() -> &'"'"'static str { "std::fs::write(a) File::create" }
#[serde(rename = "x")]
pub struct S;'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "comments, strings and serde rename pass"

  # An inline #[cfg(test)] module is exempt; code after it is not.
  lib 'pub fn a() {}
#[cfg(test)]
mod tests {
    #[test]
    fn t() { std::fs::write("a", b"x").unwrap(); if true { std::fs::remove_file("a").unwrap(); } }
}
pub fn b() {}'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "a write inside #[cfg(test)] mod passes"
  printf 'pub fn c() { std::fs::write("a", b"x").unwrap(); }\n' >>"$r/crates/x/src/lib.rs"
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a write after the test module fails"
  has "$out" "lib.rs:8: fs_write" "the line after the test module is reported"

  # A #[cfg(test)] mod declared in a file exempts that file.
  lib '#[cfg(test)]
mod helpers;'
  printf 'pub fn h() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/crates/x/src/helpers.rs"
  ws >/dev/null; rc=$?
  eq "$rc" 0 "a #[cfg(test)] mod file passes"
  lib 'mod helpers;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "the same file without #[cfg(test)] fails"

  # Path exemptions: only the crate's top-level tests/ folder.
  lib 'pub fn a() {}'
  rm -f "$r/crates/x/src/helpers.rs"
  printf 'fn t() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/crates/x/tests/t.rs"
  ws >/dev/null; rc=$?
  eq "$rc" 0 "a crate's tests/ folder passes"
  for d in "src/tests" "src/target" "src/.hidden" "src/testing" "src/nested/tests"; do
    mkdir -p "$r/crates/x/$d"
    printf 'pub fn h() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/crates/x/$d/mod.rs"
    out="$(ws)"; rc=$?
    eq "$rc" 1 "a write in $d/ fails"
    rm -rf "$r/crates/x/$d"
  done
  mkdir -p "$r/crates/x/src" "$r/target/debug"
  printf 'pub fn h() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/target/debug/gen.rs"
  ws >/dev/null; rc=$?
  eq "$rc" 0 "the workspace-root target/ is skipped"
  rm -rf "$r/target"
  printf 'pub fn h() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/crates/x/src/testing.rs"
  out="$(ws)"; rc=$?
  eq "$rc" 1 "src/testing.rs is not exempt by path"
  rm -f "$r/crates/x/src/testing.rs"
  mkdir -p "$r/other/tests"
  printf 'pub fn h() { std::fs::write("a", b"x").unwrap(); }\n' >"$r/other/tests/t.rs"
  ws >/dev/null; rc=$?
  eq "$rc" 1 "a tests/ folder with no Cargo.toml beside it is not exempt"
  rm -rf "$r/other"

  # An allowlist entry makes a site pass only at its exact count.
  lib 'pub fn h() { std::fs::write("a", b"x").unwrap(); }'
  printf 'crates/x/src/lib.rs | fs_write | 1 | test of the guard\n' >"$r/scripts/write-surface-allowlist.txt"
  ws >/dev/null; rc=$?
  eq "$rc" 0 "an allowlisted site passes at its count"
  lib 'pub fn h() { std::fs::write("a", b"x").unwrap(); }
pub fn i() { std::fs::write("b", b"x").unwrap(); }'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a second site of an allowlisted rule fails"
  has "$out" "2 match" "the new count is reported"
  has "$out" "allowlist says 1" "the listed count is reported"
  lib 'pub fn h() { std::fs::remove_file("a").unwrap(); std::fs::write("a", b"x").unwrap(); }'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a different rule in an allowlisted file fails"
  has "$out" "remove" "the new rule is named"
  lib 'pub fn h() {}'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a stale allowlist entry fails"
  has "$out" "matches nothing" "the stale entry is named"

  # The allowlist file is required, and must be well formed.
  rm "$r/scripts/write-surface-allowlist.txt"
  out="$(ws)"; rc=$?
  eq "$rc" 2 "a missing allowlist is an error"
  has "$out" "allowlist file missing" "the missing file is named"
  for bad in 'crates/x/src/lib.rs | nope | 1 | reason' 'crates/x/src/lib.rs | fs_write | 1' \
      'crates/x/src/lib.rs | fs_write | many | reason' 'crates/x/src/lib.rs | fs_write | 0 | reason'; do
    printf '%s\n' "$bad" >"$r/scripts/write-surface-allowlist.txt"
    ws >/dev/null; rc=$?
    eq "$rc" 2 "malformed entry is an error: $bad"
  done

  # The [write] marker: a marked site must sit in a file that compiles only
  # with the write feature (its mod line, or an ancestor's, is gated).
  local w='pub fn h() { std::fs::write("a", b"x").unwrap(); }'
  printf 'crates/x/src/w.rs | fs_write | 1 | [write] test of the marker\n' >"$r/scripts/write-surface-allowlist.txt"
  printf '%s\n' "$w" >"$r/crates/x/src/w.rs"
  lib '#[cfg(feature = "write")]
mod w;'
  out="$(ws)"; rc=$?
  eq "$rc" 0 "a marked site behind a gated mod line passes"
  has "$out" "1 \[write\] file" "the gated file is counted"
  lib '#[cfg(feature = "write")]
/// Docs between the gate and the line.
#[allow(dead_code)]
pub(crate) mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "a gate among other attributes and docs passes"
  lib 'mod w;'
  out="$(ws)"; rc=$?
  eq "$rc" 1 "a marked site in an ungated file fails"
  has "$out" "crates/x/src/w.rs" "the ungated file is named"
  has "$out" "builds without the write feature" "the rule is stated"
  lib '// #[cfg(feature = "write")]
mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "a gate in a comment is not a gate"
  lib 'const G: &str = "#[cfg(feature = \"write\")]";
mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "a gate in a string is not a gate"
  lib '#[cfg(feature = "writer")]
mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "another feature is not the write gate"
  lib '#[cfg(feature = "write")]
mod other;
mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "the gate on another mod line does not count"
  lib '#[cfg(feature = "write")]
mod w;
#[cfg(not(feature = "write"))]
mod w;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "every declaration of the module must be gated"
  # An ancestor's gate covers the files below it.
  rm -f "$r/crates/x/src/w.rs"
  mkdir -p "$r/crates/x/src/a"
  printf 'mod w;\n' >"$r/crates/x/src/a/mod.rs"
  printf '%s\n' "$w" >"$r/crates/x/src/a/w.rs"
  printf 'crates/x/src/a/w.rs | fs_write | 1 | [write] test of the marker\n' >"$r/scripts/write-surface-allowlist.txt"
  lib '#[cfg(feature = "write")]
mod a;'
  ws >/dev/null; rc=$?
  eq "$rc" 0 "an ancestor's gate covers a marked site"
  lib 'mod a;'
  ws >/dev/null; rc=$?
  eq "$rc" 1 "no gate up to the crate root fails"
  # The same site without the marker is an ordinary entry: no gate needed.
  printf 'crates/x/src/a/w.rs | fs_write | 1 | test of the guard\n' >"$r/scripts/write-surface-allowlist.txt"
  ws >/dev/null; rc=$?
  eq "$rc" 0 "an unmarked entry needs no gate"
  rm -rf "$r/crates/x/src/a"

  # The repo itself is clean against its own allowlist.
  "$g" >/dev/null 2>&1; rc=$?
  eq "$rc" 0 "this repo passes its own allowlist"
}

case_build_helper_args() {
  # Argument errors exit 2 before any build (no cargo is run).
  local out rc
  out=$("$SCRIPTS/build-helper.sh" --bogus 2>&1); rc=$?
  eq "$rc" 2 "an unknown argument exits 2"
  has "$out" "unknown argument" "an unknown argument is named"
  out=$("$SCRIPTS/build-helper.sh" --target 2>&1); rc=$?
  eq "$rc" 2 "--target without a value exits 2"
  out=$("$SCRIPTS/build-helper.sh" --out 2>&1); rc=$?
  eq "$rc" 2 "--out without a value exits 2"
  has "$out" "usage:" "usage is printed"
  "$SCRIPTS/build-helper.sh" --help >/dev/null 2>&1; rc=$?
  eq "$rc" 0 "--help exits 0"
  # A target other than the host cannot be verified: refused before building.
  out=$("$SCRIPTS/build-helper.sh" --target not-the-host-triple --out "$T/dist" 2>&1); rc=$?
  eq "$rc" 1 "a foreign target exits 1"
  has "$out" "is not the host" "a foreign target is explained"
  if [ -e "$T/dist" ]; then fail "a refused run creates no out dir"; else pass; fi
}

case_build_helper_targets() {
  # BUILD_HELPER_HOST pretends to be another host; honoured only under RBX_TEST=1.
  local out rc B="$SCRIPTS/build-helper.sh"
  # Windows without a static runtime: one clear line, before anything is built.
  out=$(envrun env RUSTFLAGS= "$B" --target x86_64-pc-windows-msvc --out "$T/dist" 2>&1); rc=$?
  eq "$rc" 1 "a Windows target without crt-static exits 1"
  has "$out" "^build-helper: .*+crt-static" "the static runtime is named"
  eq "$(grep -c '^build-helper:' <<<"$out")" 1 "one build-helper line"
  out=$(envrun env RUSTFLAGS='-C target-cpu=native' "$B" --target x86_64-pc-windows-msvc --out "$T/dist" 2>&1); rc=$?
  eq "$rc" 1 "other flags do not satisfy it"
  has "$out" "+crt-static" "still named"
  # With the flag, a Windows target on a Mac host is refused as foreign.
  out=$(envrun env BUILD_HELPER_HOST=aarch64-apple-darwin RUSTFLAGS='-C target-feature=+crt-static' "$B" --target x86_64-pc-windows-msvc --out "$T/dist" 2>&1); rc=$?
  eq "$rc" 1 "a Windows target on a Mac host exits 1"
  has "$out" "is not the host aarch64-apple-darwin" "it is refused as foreign"
  hasnt "$out" "building rbx-analyze" "nothing is built"
  # The Intel Mac target on an Apple Silicon host is accepted, up to Rosetta.
  printf '#!/usr/bin/env bash\necho "arch $*" >>"%s/ctl/calls.log"\nexit 0\n' "$T" >"$T/bin/arch"
  chmod +x "$T/bin/arch"
  out=$(envrun env BUILD_HELPER_HOST=aarch64-apple-darwin "$B" --target x86_64-apple-darwin --out "$T/dist" 2>&1); rc=$?
  hasnt "$out" "is not the host" "the Intel Mac target is not refused"
  has "$out" "building rbx-analyze for x86_64-apple-darwin" "the build starts"
  eq "$(calls 'arch -x86_64 /usr/bin/true')" 1 "Rosetta was probed"
  # No Rosetta: a clear failure, not a skip.
  printf '#!/usr/bin/env bash\nexit 1\n' >"$T/bin/arch"
  out=$(envrun env BUILD_HELPER_HOST=aarch64-apple-darwin "$B" --target x86_64-apple-darwin --out "$T/dist" 2>&1); rc=$?
  eq "$rc" 1 "no Rosetta exits 1"
  has "$out" "Rosetta 2 is not installed" "it says why"
  # Without RBX_TEST the override is ignored.
  out=$(env -u RBX_TEST BUILD_HELPER_HOST=aarch64-apple-darwin PATH="$T/bin:$PATH" "$B" --target x86_64-apple-darwin --out "$T/dist" 2>&1); rc=$?
  has "$out" "is not the host" "the override needs RBX_TEST=1"
  if [ -e "$T/dist" ]; then fail "refused runs create no out dir"; else pass; fi
}

case_shellcheck() {
  files=("$SCRIPTS"/*.sh "$SCRIPTS"/lib/*.sh "$SCRIPTS"/testcopy/*.sh "$SCRIPTS"/testcopy/lib/*.sh "$SCRIPTS"/tests/run.sh)
  for f in "$HERE"/cases-*.sh; do
    [ -e "$f" ] && files+=("$f")
  done
  for f in "${files[@]}"; do
    if bash -n "$f"; then pass; else fail "syntax: $f"; fi
  done
  if command -v shellcheck >/dev/null; then
    if shellcheck -x -P SCRIPTDIR "${files[@]}"; then pass; else fail "shellcheck"; fi
  else
    echo "  (shellcheck not installed: skipped)" >&2
  fi
}

# ---- public-check ---------------------------------------------------------

case_public_check() {
  local g="$SCRIPTS/publish/public-check.py" r="$T/pc" out rc
  local H="/ho""me" U="/Us""ers" R="/ro""ot"
  mkdir -p "$r/.cargo" "$r/crates/a"
  git init -q "$r"
  good_tree() {
    find "$r" -mindepth 1 -not -path "$r/.git" -not -path "$r/.git/*" -not -path "$r/.cargo" -not -path "$r/crates" -not -path "$r/crates/a" -delete
    rm -f "$r/.cargo/config.toml" "$r/crates/a/Cargo.toml"
    cp "$SCRIPTS/../COPYRIGHT" "$r/COPYRIGHT"
    printf '[workspace]\nmembers = ["crates/a"]\n[workspace.package]\nlicense = "GPL-2.0-or-later"\n' >"$r/Cargo.toml"
    printf '[package]\nname = "a"\nlicense.workspace = true\n[dependencies]\nx = { git = "https://example.test/x.git", tag = "v1" }\n' >"$r/crates/a/Cargo.toml"
  }
  pc() { git -C "$r" add -A; python3 "$g" --repo "$r" "$@" 2>&1; }
  # one(<rule> <file> <content>): the file with that content yields exactly that rule
  hit() { good_tree; mkdir -p "$(dirname "$r/$2")"; printf '%s\n' "$3" >"$r/$2"; out="$(pc)"; rc=$?
    eq "$rc" 1 "$4: fails"; has "$out" "^$1 $2:" "$4: names the rule and file"; }
  miss() { good_tree; mkdir -p "$(dirname "$r/$1")"; printf '%s\n' "$2" >"$r/$1"; out="$(pc)"; rc=$?
    eq "$rc" 0 "$3: passes ($out)"; }

  good_tree
  out="$(pc)"; rc=$?
  eq "$rc" 0 "a clean tree passes"
  eq "$(python3 "$g" --bogus >/dev/null 2>&1; echo $?)" 2 "usage error exits 2"
  eq "$(python3 "$g" --repo "$r" --allowlist "$T/none" >/dev/null 2>&1; echo $?)" 2 "a missing explicit allowlist exits 2"

  # manifest-source
  hit manifest-source crates/a/Cargo.toml 'x = { git = "ssh://git@host.test/x.git" }' "ssh git source"
  hit manifest-source crates/a/Cargo.toml 'x = { git = "git@host.test:o/x.git" }' "scp-style git source"
  hit manifest-source crates/a/Cargo.toml 'x = { git = "file:///tmp/x" }' "file git source"
  hit manifest-source crates/a/Cargo.toml 'x = { git = "http://host.test/x.git" }' "plain http git source"
  hit manifest-source crates/a/Cargo.toml 'x = { path = "../../../outside" }' "path leaving the repo"
  hit manifest-source .cargo/config.toml '[patch."https://host.test/x.git"]' "patch table"
  hit manifest-source .cargo/config.toml '[source.crates-io]' "source table"
  hit manifest-source .cargo/config.toml 'x = { path = "../outside" }' "config path leaving the repo"
  miss crates/a/Cargo.toml 'x = { git = "https://host.test/x.git", tag = "v1" }' "https git source"
  miss crates/a/Cargo.toml 'x = { path = "../b" }' "path inside the repo"
  miss crates/a/Cargo.toml '# git = "ssh://host.test/x.git"' "a commented source"
  miss README.md 'clone git@host.test:o/x.git' "git@ in a doc (not a manifest)"
  miss .cargo/config.toml '[net]
git-fetch-with-cli = true' "net setting in the cargo config"

  # lock-source
  hit lock-source Cargo.lock 'source = "git+ssh://host.test/x.git#abc"' "ssh lock source"
  hit lock-source Cargo.lock 'source = "registry+https://example.test/index"' "foreign registry"
  miss Cargo.lock 'source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "10.0.1abcdef"' "crates.io source and a checksum"
  miss Cargo.lock 'source = "git+https://github.com/o/x.git?tag=v1#0123456789abcdef"' "https git lock source"

  # home-path
  hit home-path docs/a.md "see $H/bob/code" "home path"
  hit home-path docs/a.md "in $U/bob/Music" "macOS home path"
  hit home-path docs/a.md "at $R/.ssh" "root home path"
  hit home-path docs/a.md 'at C:\Us''ers\bob\x' "Windows home path"
  miss docs/a.md "see $H/<name>/code, \$HOME/.cache, ~/.config, \${HOME}/x" "placeholders and variables"

  # private-ip
  for pre in 10.1.2 172.16.0 172.31.255 192.168.1 100.64.0 169.254.1; do
    hit private-ip docs/a.md "host $pre.7 here" "private $pre.7"
  done
  hit private-ip docs/a.md "addr f""d12:3456::1" "unique-local IPv6"
  miss docs/a.md "version 10.0.1, 8.8.8.8, 172.32.0.1, 192.169.0.1, 1.10.1.2.3, 100.128.0.1" "versions and public addresses"

  # sensitive-file
  for f in .env .env.local .env.production prod.env a/id_rsa id_ed25519.pub k.pem k.key c.p12 c.pfx master.db master.db-wal x.sqlite3 x.db \
           t.mp3 t.m4a t.flac t.wav t.aiff t.ogg t.opus CLAUDE.local.md .claude/agents/x.md .crew/crew; do
    hit sensitive-file "$f" "x" "sensitive path $f"
  done
  miss rbx-sdk.env.example 'A=1' "an .env.example file"
  miss .env.example 'A=1' "a .env.example file"
  miss .env.sample 'A=1' "a .env.sample file"
  hit manifest-source .cargo/config '[patch."https://host.test/x.git"]' "legacy cargo config"
  hit home-path docs/a.md "cd $H/bob" "home path without a trailing slash"
  hit home-path docs/a.md "cd $U/bob" "macOS home path without a trailing slash"
  miss docs/a.md "see $H/<name> and $H/\$USER and ${H}x" "home placeholders without a slash"
  good_tree; : >"$r/untracked.env"; out="$(python3 "$g" --repo "$r" 2>&1)"; rc=$?
  eq "$rc" 0 "an untracked file is not checked"
  miss docs/keyboard.md 'text about a key' "a doc with key in the text"

  # licence
  good_tree; rm "$r/COPYRIGHT"; out="$(pc)"; rc=$?
  eq "$rc" 1 "missing COPYRIGHT fails"; has "$out" "^licence COPYRIGHT:" "missing COPYRIGHT named"
  good_tree; printf 'GPL version 2 only\n' >"$r/COPYRIGHT"; out="$(pc)"; rc=$?
  eq "$rc" 1 "COPYRIGHT without the sentence fails"; has "$out" "or later" "the sentence is named"
  good_tree; sed -i 's/GPL-2.0-or-later/GPL-2.0-only/' "$r/Cargo.toml"; out="$(pc)"; rc=$?
  eq "$rc" 1 "another licence fails"; has "$out" "^licence Cargo.toml:" "the manifest is named"
  good_tree; printf '[workspace]\nmembers = ["crates/a"]\n' >"$r/Cargo.toml"; out="$(pc)"; rc=$?
  eq "$rc" 1 "an unresolved workspace licence fails"; has "$out" "^licence crates/a/Cargo.toml:" "the member is named"

  # allowlist: exempts only its glob and rule
  good_tree; mkdir -p "$r/fx" "$r/other"; : >"$r/fx/t.mp3"; : >"$r/other/t.mp3"
  printf 'fx/* | sensitive-file | generated tones\n' >"$T/al.txt"
  out="$(pc --allowlist "$T/al.txt")"; rc=$?
  eq "$rc" 1 "an allowlist does not cover other paths"; has "$out" "other/t.mp3" "the other path is still found"; hasnt "$out" "fx/t.mp3" "the listed path is exempt"
  rm -r "$r/other"; out="$(pc --allowlist "$T/al.txt")"; rc=$?
  eq "$rc" 0 "the glob exempts its path"
  printf 'fx/* | home-path | wrong rule\n' >"$T/al.txt"
  out="$(pc --allowlist "$T/al.txt")"; rc=$?
  eq "$rc" 1 "an entry exempts only its rule"
  printf 'fx/* | sensitive-file | ok\ngone/* | sensitive-file | nothing here\n' >"$T/al.txt"
  out="$(pc --allowlist "$T/al.txt")"; rc=$?
  eq "$rc" 1 "a stale entry fails"; has "$out" "stale" "the stale entry is named"
  printf 'fx/* | sensitive-file |\n' >"$T/al.txt"
  out="$(pc --allowlist "$T/al.txt")"; rc=$?
  eq "$rc" 1 "an entry without a reason fails"; has "$out" "needs" "the format is stated"

  # the real repo is clean
  out="$(python3 "$g" --repo "$SCRIPTS/.." 2>&1)"; rc=$?
  eq "$rc" 0 "this repo passes its own check ($out)"
}

# The dev tool's grants are counted where they are written: one more
# AccessMode::ReadWrite in tools/rbx-addtrack/src/edit.rs than its allowlist
# entry says fails the check.
case_write_surface_counts_the_dev_tool_s_grants() {
  local g="$SCRIPTS/check-write-surface.py" r="$T/wsg" out rc f="tools/rbx-addtrack/src/edit.rs"
  mkdir -p "$r/tools/rbx-addtrack/src" "$r/scripts"
  printf '[package]\nname = "rbx-addtrack"\n' >"$r/tools/rbx-addtrack/Cargo.toml"
  cp "$SCRIPTS/../$f" "$r/$f"
  grep "^$f |" "$SCRIPTS/write-surface-allowlist.txt" >"$r/scripts/write-surface-allowlist.txt"
  has "$(cat "$r/scripts/write-surface-allowlist.txt")" "$f | db_readwrite | 3 |" "edit.rs has its three grants allowlisted"
  out="$("$g" --root "$r" 2>&1)"; rc=$?
  eq "$rc" 0 "edit.rs as it is passes with its own entries ($out)"
  printf '\npub fn more() -> rbx_sdk::AccessMode { rbx_sdk::AccessMode::ReadWrite }\n' >>"$r/$f"
  out="$("$g" --root "$r" 2>&1)"; rc=$?
  eq "$rc" 1 "one more grant in edit.rs fails"
  has "$out" "$f: db_readwrite: 4 match(es), allowlist says 3" "the count is named"
}

# ---- no prompts, no config override ---------------------------------------

case_git_env() {
  has "$(grep -n 'GIT_TERMINAL_PROMPT=0' "$SCRIPTS/lib/common.sh")" "export GIT_TERMINAL_PROMPT=0" "common.sh exports GIT_TERMINAL_PROMPT=0"
  has "$(grep -n 'GIT_TERMINAL_PROMPT=0' "$SCRIPTS/../Makefile")" "export GIT_TERMINAL_PROMPT=0" "the Makefile exports GIT_TERMINAL_PROMPT=0"
  # No script may drop the machine's git settings. The tests are excepted: the
  # runner isolates itself, and a case may point one child at a test config.
  local hits
  hits="$(grep -rnE 'GIT_CONFIG_(GLOBAL|NOSYSTEM)' "$SCRIPTS" | grep -v "^$HERE/" | grep -v '^[^:]*:[0-9]*:[[:space:]]*#' || true)"
  eq "$hits" "" "no script sets GIT_CONFIG_GLOBAL or GIT_CONFIG_NOSYSTEM"
}

# ---- runner ---------------------------------------------------------------

# Cases that belong to one script live beside it: tests/cases-<name>.sh.
for f in "$HERE"/cases-*.sh; do
  [ -e "$f" ] || continue
  # shellcheck source=/dev/null
  . "$f"
done

only="${1:-}"
for fn in $(declare -F | awk '{print $3}' | grep '^case_'); do
  [ -z "$only" ] || [ "$fn" = "case_$only" ] || continue
  echo "== ${fn#case_}"
  world
  (
    set +e
    "$fn"
  )
  teardown
done

p=$(wc -l <"$PASSES")
f=$(wc -l <"$FAILS")
rm -f "$PASSES" "$FAILS"
echo "script tests: $p checks passed, $f failed"
[ "$f" -eq 0 ]
