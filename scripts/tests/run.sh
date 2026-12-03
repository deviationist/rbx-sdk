#!/usr/bin/env bash
# Script tests. No network: upstream and mirror are bare repos in a temp dir,
# and cargo, rustup, make and sendmail are stubs on PATH. Nothing here can
# reach GitHub, the real mirror or a real mailbox.
set -uo pipefail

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
  mkdir -p "$T/bin" "$T/ctl/mail" "$T/golden/baselines/v1.11.0" "$T/cache" "$T/state" "$T/home"
  : >"$T/ctl/calls.log"
  echo "1.99.0-x86_64-unknown-linux-gnu" >"$T/ctl/toolchains"
  build_stubs
  build_upstream
  git init -q --bare -b main "$T/mirror.git"
  build_sdk
  echo '{"results":{}}' >"$T/golden/baselines/v1.11.0/default.json"
  echo '{"results":{"a":1}}' >"$T/golden/baselines/v1.11.0/rbxport.json"
}

teardown() {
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
  printf '[toolchain]\nchannel = "1.99.0"\n' >"$s/rust-toolchain.toml"
  echo "# lock" >"$s/Cargo.lock"
  echo "/golden/local/" >"$s/.gitignore"
  cp -r "$SCRIPTS" "$s/scripts"
  rm -rf "$s/scripts/tests"
  git -C "$s" add -A
  git -C "$s" commit -q -m init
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
case $1 in
  update) exit "$(rc_for update "$ident")" ;;
  test)
    [ -f "$ctl/test_sleep" ] && sleep "$(cat "$ctl/test_sleep")"
    exit "$(rc_for test "$ident")"
    ;;
  build) exit 0 ;;
  run)
    args=("$@")
    sub=""
    out=""
    file=""
    for ((i = 0; i < ${#args[@]}; i++)); do
      case ${args[$i]} in
        compare | baseline) sub=${args[$i]} ;;
        --results-out) out=${args[$((i + 1))]} ;;
        --baseline-file) file=1 ;;
      esac
    done
    [ -f "$ctl/compare_sleep" ] && sleep "$(cat "$ctl/compare_sleep")"
    if [ "$sub" = compare ]; then
      key="$ident@$chan${file:++file}"
      [ -n "$out" ] && echo "{\"stub\":\"$key\"}" >"$out"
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
  cat >"$T/bin/make" <<'EOF'
#!/usr/bin/env bash
echo "make $*" >>"$RBX_STUB_CTL/calls.log"
if [ -f "$RBX_STUB_CTL/make_rc" ]; then exit "$(cat "$RBX_STUB_CTL/make_rc")"; fi
exit 0
EOF
  cat >"$T/bin/sendmail" <<'EOF'
#!/usr/bin/env bash
d=$RBX_STUB_CTL/mail
n=$(find "$d" -name 'mail-*.txt' | wc -l)
echo "$*" >"$d/args-$n"
cat >"$d/mail-$n.txt"
EOF
  chmod +x "$T/bin/"*
}

envrun() {
  env RBX_TEST=1 RBX_TEST_ROOT="$T" \
    RBX_UPSTREAM_URL="file://$T/up.git" RBX_MIRROR_URL="file://$T/mirror.git" \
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
clear_cache() { rm -f "$T/state/canary/verdicts.tsv"; }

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
  for kind in tag rev; do
    rm -rf "$T/tree"
    cp -r "$T/sdk" "$T/tree"
    if [ "$kind" = tag ]; then val=v1.12.0; else val=$(usha v1.12.0); fi
    out=$(envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$T/cache/upstream.git' $kind $val" 2>&1)
    eq "$?" 0 "pin_rewrite $kind: $out"
    eq "$(grep -c "^rbl-.*git = \"file://$T/mirror.git\", $kind = \"$val\" }" "$T/tree/Cargo.toml")" 4 "all four rbl lines carry $kind $val"
    hasnt "$(cat "$T/tree/Cargo.toml")" "v1.11.0" "no old pin left ($kind)"
    has "$(cat "$T/tree/crates/rbx-sdk/src/version.rs")" "UPSTREAM_TAG: &str = \"$val\";" "UPSTREAM_TAG ($kind)"
    eq "$(cat "$T/tree/rust-toolchain.toml")" "$(git -C "$up" show "$val:rust-toolchain.toml")" "toolchain file from upstream ($kind)"
    has "$(cat "$T/tree/Cargo.toml")" "serde = " "other lines untouched"
  done
  out=$(envrun bash -c ". '$T/sdk/scripts/lib/common.sh'; pin_rewrite '$T/tree' '$T/cache/upstream.git' tag v0.0.0-nope" 2>&1)
  if [ "$?" -ne 0 ]; then pass; else fail "pin_rewrite must fail for a ref upstream lacks"; fi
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
  eq "$(mails)" 1 "CLEAN sends no mail"
  # a changed baseline invalidates the cache
  echo '{"results":{"b":2}}' >"$T/golden/baselines/v1.11.0/default.json"
  n=$(calls 'cargo test')
  canary --only v1.12.0
  if [ "$(calls 'cargo test')" -gt "$n" ]; then pass; else fail "changed baseline must rebuild"; fi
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
  has "$(cat "$T/sdk/rust-toolchain.toml")" "1.100.0" "toolchain from upstream"
  has "$(git -C "$T/sdk" log -1 --format=%s)" "bump upstream to v1.12.0" "commit message"
  eq "$(git -C "$T/sdk" status --porcelain | wc -l)" 0 "tree clean after the commit"
  has "$(cat "$T/ctl/calls.log")" "make check" "make check ran"
  has "$(cat "$T/ctl/calls.log")" "cargo update -p rbl-analysis" "cargo update ran"
  has "$(cat "$T/ctl/calls.log")" "features reference" "reference build ran"
  eq "$(calls 'compare')" 0 "no compare without a corpus"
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

case_guard() {
  run env RBX_UPSTREAM_URL=https://example.invalid/x.git "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "non-file URL refused"
  has "$OUT" "test guard" "guard says why"
  run env RBX_MIRROR_URL=ssh://git@example.invalid/x.git "$T/sdk/scripts/canary.sh"
  eq "$RC" 30 "non-file mirror refused"
  run env RBX_SENDMAIL=/usr/sbin/sendmail "$T/sdk/scripts/mirror-sync.sh"
  eq "$RC" 30 "sendmail outside the temp root refused"
  has "$OUT" "RBX_SENDMAIL" "guard names the variable"
}

case_units() {
  d="$SCRIPTS/../deploy/systemd"
  has "$(cat "$d/rbx-sdk-nightly.service.in")" "SuccessExitStatus=10" "service tolerates exit 10"
  has "$(cat "$d/rbx-sdk-nightly.service.in")" "@CHECKOUT@/scripts/canary.sh" "service runs canary"
  has "$(cat "$d/rbx-sdk-nightly.timer.in")" "Europe/Oslo" "timer zone"
  has "$(cat "$d/rbx-sdk-nightly.timer.in")" "RandomizedDelaySec" "timer delay"
}

case_shellcheck() {
  files=("$SCRIPTS"/*.sh "$SCRIPTS"/lib/common.sh "$SCRIPTS"/tests/run.sh)
  for f in "${files[@]}"; do
    bash -n "$f" && pass || fail "syntax: $f"
  done
  if command -v shellcheck >/dev/null; then
    if shellcheck -x "${files[@]}"; then pass; else fail "shellcheck"; fi
  else
    echo "  (shellcheck not installed: skipped)" >&2
  fi
}

# ---- runner ---------------------------------------------------------------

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
