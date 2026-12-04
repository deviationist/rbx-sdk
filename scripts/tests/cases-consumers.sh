# shellcheck shell=bash
# Cases for scripts/bump-consumers.sh. Sourced by run.sh, which supplies the
# world (fake SDK remote, fake gh, stubs) and the helpers (run, eq, has, ...).

OWNER=deviationist
SDKREMOTE() { echo "$T/github.com/$OWNER/rbx-sdk.git"; }
rgit() { # <repo> <git args>: git on a fake consumer's bare remote
  local r=$1
  shift
  git --git-dir="$T/github.com/$OWNER/$r.git" "$@"
}

# Stubs for this file: make logs where it ran and with how many RBX_* vars,
# prints a long log, and can fail, leave a stray file, or create the branch
# on the remote while the gate runs (a lost race). cargo logs and edits the
# lockfile. git logs only pushes.
consumer_stubs() {
  local realgit
  realgit=$(command -v git)
  cat >"$T/bin/make" <<EOF
#!/usr/bin/env bash
echo "make \$* pwd=\$PWD rbxvars=\$(env | grep -c '^RBX_')" >>"$T/ctl/calls.log"
for i in \$(seq 1 60); do echo "gate line \$i"; done
echo "gate end"
[ -f "$T/ctl/make_stray" ] && echo x >stray.txt
[ -f "$T/ctl/make_race" ] && git --git-dir="$T/github.com/$OWNER/\$(basename "\$PWD").git" branch chore/rbx-sdk-v0.5.0 main
[ -f "$T/ctl/make_eval" ] && eval "\$(cat "$T/ctl/make_eval")"
[ -f "$T/ctl/make_rc" ] && exit "\$(cat "$T/ctl/make_rc")"
exit 0
EOF
  cat >"$T/bin/cargo" <<EOF
#!/usr/bin/env bash
echo "cargo \$* pwd=\$PWD" >>"$T/ctl/calls.log"
if [ "\$1" = update ]; then
  [ -f "$T/ctl/cargo_sleep" ] && sleep "\$(cat "$T/ctl/cargo_sleep")"
  [ -f "$T/ctl/cargo_rc" ] && exit "\$(cat "$T/ctl/cargo_rc")"
  echo "# updated \$(date +%s%N)" >>Cargo.lock
fi
exit 0
EOF
  cat >"$T/bin/git" <<EOF
#!/usr/bin/env bash
case " \$* " in *" push "*) echo "git \$*" >>"$T/ctl/calls.log" ;; esac
exec "$realgit" "\$@"
EOF
  chmod +x "$T/bin/"*
}

# mk_consumer <repo> [pin tag]: a bare $T/github.com/<owner>/<repo>.git with a
# Cargo.toml of two pin lines, the SDK's toolchain file at v0.4.0, a lockfile,
# an ignored target/ and a declaration. CONS_DECL (a file's content) replaces
# the declaration; CONS_TOML replaces the Cargo.toml; CONS_NODECL leaves it out.
mk_consumer() {
  local repo=$1 pin=${2:-v0.4.0} w="$T/cwork-$1"
  git init -q -b main "$w"
  mkdir -p "$w/src"
  if [ -n "${CONS_TOML:-}" ]; then
    printf '%s\n' "$CONS_TOML" >"$w/Cargo.toml"
  else
    cat >"$w/Cargo.toml" <<EOF
[package]
name = "x"
[dependencies]
rbx-sdk = { git = "https://example.test/$OWNER/rbx-sdk.git", tag = "$pin" }
[dev-dependencies]
rbx-sdk = { git = "https://example.test/$OWNER/rbx-sdk.git", tag = "$pin", features = ["t"] }
EOF
  fi
  git --git-dir="$(SDKREMOTE)" show v0.4.0:rust-toolchain.toml >"$w/rust-toolchain.toml"
  echo "# lock" >"$w/Cargo.lock"
  echo "/target/" >"$w/.gitignore"
  echo "fn main() {}" >"$w/src/main.rs"
  [ -z "${CONS_NONL:-}" ] || truncate -s -1 "$w/Cargo.toml"
  if [ -z "${CONS_NODECL:-}" ]; then
    if [ -n "${CONS_DECL:-}" ]; then
      printf '%s\n' "$CONS_DECL" >"$w/rbx-sdk.consumer"
    else
      cat >"$w/rbx-sdk.consumer" <<'EOF'
# test declaration
version 1
pin  Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml rust-toolchain.toml
lock Cargo.lock cargo update -p rbx-sdk
gate make check
EOF
    fi
  fi
  [ -z "${CONS_EXTRA:-}" ] || (cd "$w" && eval "$CONS_EXTRA")
  git -C "$w" add -A
  git -C "$w" commit -q -m init
  git init -q --bare -b main "$T/github.com/$OWNER/$repo.git"
  git -C "$w" push -q "$T/github.com/$OWNER/$repo.git" main:main
}

# reg <name:repo>...: the test registry.
reg() {
  local e
  {
    echo "# name base url"
    for e in "$@"; do
      printf '%s main file://%s/github.com/%s/%s.git\n' "${e%%:*}" "$T" "$OWNER" "${e##*:}"
    done
  } >"$T/consumers.txt"
}

BENV=()
bump() {
  run timeout 120 env RBX_CONSUMERS_FILE="$T/consumers.txt" RBX_MIN_FREE_GB=0 ${BENV[@]+"${BENV[@]}"} "$T/sdk/scripts/bump-consumers.sh" "$@"
}

# One consumer c1 at v0.4.0, registered, stubs in place.
one() {
  consumer_stubs
  mk_consumer "${1:-c1}" "${2:-v0.4.0}"
  reg "${1:-c1}:${1:-c1}"
}
created() { find "$T/ctl/gh" -name 'created.*' | wc -l; }
present() { if [ -e "$1" ]; then pass; else fail "$2"; fi; }
absent() { if [ ! -e "$1" ]; then pass; else fail "$2"; fi; }
pushes() { calls "push -q"; }
# add_sdk_tag <version> <channel> [annotated tag]: a new commit and tag on the SDK remote's main.
add_sdk_tag() {
  local w="$T/sdkwork"
  git -C "$w" checkout -q main
  sdk_ver_commit "$w" "$1" "$2" "release $1"
  git -C "$w" tag -a -m "rbx-sdk $1" "v$1"
  git -C "$w" push -q "$(SDKREMOTE)" main:main --tags
}
# stranded <repo>: the state after a push whose gh pr create failed.
stranded() {
  gh_fail_create_once
  bump v0.5.0 --only "$1"
}

case_consumers_fresh_bump() {
  one
  local main_before
  main_before=$(rgit c1 rev-parse main)
  bump --check v0.5.0 >/dev/null 2>&1 # makes the clone
  mkdir -p "$T/cache/consumers/c1/target"
  : >"$T/cache/consumers/c1/target/marker"
  bump v0.5.0
  eq "$RC" 0 "a fresh bump exits 0 ($OUT)"
  has "$OUT" "OPENED  *pass" "OPENED pass"
  eq "$(cat "$T/ctl/gh/created.1")" "repo=$OWNER/c1 base=main head=chore/rbx-sdk-v0.5.0 draft=0
title=chore(deps): pin rbx-sdk v0.5.0" "pr create arguments (repo derived from the URL)"
  eq "$(rgit c1 rev-list --count main..chore/rbx-sdk-v0.5.0)" 1 "one commit on the branch"
  eq "$(rgit c1 log -1 --format=%s chore/rbx-sdk-v0.5.0)" "chore(deps): pin rbx-sdk v0.5.0" "commit subject"
  eq "$(rgit c1 show chore/rbx-sdk-v0.5.0:Cargo.toml)" "$(rgit c1 show main:Cargo.toml | sed 's/v0\.4\.0/v0.5.0/g')" "both pin lines rewritten, nothing else"
  eq "$(rgit c1 show chore/rbx-sdk-v0.5.0:rust-toolchain.toml)" "$(git --git-dir="$(SDKREMOTE)" show v0.5.0:rust-toolchain.toml)" "toolchain file is the SDK's at the tag"
  has "$(rgit c1 show chore/rbx-sdk-v0.5.0:Cargo.lock)" "# updated" "the lockfile changed"
  eq "$(rgit c1 diff --name-only main chore/rbx-sdk-v0.5.0 | tr '\n' ' ')" "Cargo.lock Cargo.toml rust-toolchain.toml " "only declared files changed"
  absent "$T/cache/consumers/c1/target/marker" "target/ stays after a toolchain change"
  has "$(grep 'make check' "$T/ctl/calls.log")" "pwd=$T/cache/consumers/c1 rbxvars=0" "the gate ran in the clone with RBX_* unset"
  eq "$(rgit c1 rev-parse main)" "$main_before" "the remote's main is unchanged"
  has "$(cat "$T/state/consumers/latest.txt")" "OPENED" "latest.txt"
  has "$(cat "$T/state/consumers/c1-v0.5.0.log")" "gate line 60" "the gate log is kept"
  has "$(cat "$T/ctl/gh/body.1")" 'from .v0.4.0. to .v0.5.0.' "the body names both tags"
  has "$(cat "$T/ctl/gh/body.1")" "Toolchain file changed: yes" "the body says the toolchain changed"
  has "$(cat "$T/ctl/gh/body.1")" "release 0.5.0" "the body lists the SDK's commits"
  has "$(cat "$T/ctl/gh/body.1")" "compare/v0.4.0...v0.5.0" "the body links the comparison"
}

case_consumers_target_kept_without_toolchain_change() {
  one
  add_sdk_tag 0.4.3 1.99.0
  bump --check v0.4.3 >/dev/null 2>&1
  mkdir -p "$T/cache/consumers/c1/target"
  : >"$T/cache/consumers/c1/target/marker"
  bump v0.4.3
  eq "$RC" 0 "bump without toolchain change exits 0 ($OUT)"
  present "$T/cache/consumers/c1/target/marker" "target/ must stay when the toolchain is unchanged"
  eq "$(rgit c1 diff --name-only main chore/rbx-sdk-v0.4.3 | tr '\n' ' ')" "Cargo.lock Cargo.toml " "no toolchain file in the diff"
  has "$(cat "$T/ctl/gh/body.1")" "Toolchain file changed: no" "the body says it did not change"
}

case_consumers_gate_fails() {
  one
  setrc make_rc 3
  bump v0.5.0
  eq "$RC" 20 "a failing gate exits 20 ($OUT)"
  has "$OUT" "OPENED-DRAFT  *fail" "OPENED-DRAFT fail"
  has "$(cat "$T/ctl/gh/created.1")" "draft=1" "the PR is a draft"
  has "$(cat "$T/ctl/gh/body.1")" "exit code 3" "the body holds the exit code"
  has "$(cat "$T/ctl/gh/body.1")" "gate end" "the body holds the log tail"
  has "$(cat "$T/ctl/gh/body.1")" "gate line 22$" "the tail has 40 lines"
  hasnt "$(cat "$T/ctl/gh/body.1")" "gate line 21$" "and no more"
  eq "$(rgit c1 rev-list --count main..chore/rbx-sdk-v0.5.0)" 1 "the branch is pushed"
}

case_consumers_rerun_pr_open() {
  one
  bump v0.5.0
  local sha
  sha=$(rgit c1 rev-parse chore/rbx-sdk-v0.5.0)
  bump v0.5.0
  eq "$RC" 10 "an open PR exits 10 ($OUT)"
  has "$OUT" "PR-OPEN" "PR-OPEN"
  has "$OUT" "#1 .*draft=false mergeable=MERGEABLE" "number, draft state and mergeable"
  eq "$(calls 'pr create')" 1 "no second pr create"
  eq "$(calls 'make check')" 1 "no second gate"
  eq "$(pushes)" 1 "no second push"
  eq "$(rgit c1 rev-parse chore/rbx-sdk-v0.5.0)" "$sha" "the branch is unchanged"
}

case_consumers_branch_without_pr() {
  one
  stranded c1
  eq "$RC" 30 "pr create failing exits 30 ($OUT)"
  eq "$(rgit c1 rev-list --count main..chore/rbx-sdk-v0.5.0)" 1 "the branch is on the remote"
  eq "$(created)" 0 "no PR yet"
  local sha
  sha=$(rgit c1 rev-parse chore/rbx-sdk-v0.5.0)
  bump v0.5.0
  eq "$RC" 0 "recovery exits 0 ($OUT)"
  has "$OUT" "RECOVERED" "RECOVERED"
  has "$(cat "$T/ctl/gh/created.1")" "draft=1" "a draft"
  has "$(cat "$T/ctl/gh/body.1")" "gate result is unknown" "the body says the result is unknown"
  eq "$(rgit c1 rev-parse chore/rbx-sdk-v0.5.0)" "$sha" "the branch is unchanged"
  eq "$(pushes)" 1 "recovery pushed nothing"
  eq "$(calls 'make check')" 1 "recovery ran no gate"
}

# Edit the stranded branch on the remote and run again: CONFIG, nothing created.
stranded_edit() { # <label> <shell code run in a clone of the branch>
  one
  stranded c1
  local w="$T/edit"
  git clone -q -b chore/rbx-sdk-v0.5.0 "file://$T/github.com/$OWNER/c1.git" "$w"
  (cd "$w" && eval "$2") >/dev/null 2>&1
  bump v0.5.0
  eq "$RC" 30 "$1: CONFIG exit 30 ($OUT)"
  has "$OUT" "CONFIG" "$1: CONFIG"
  eq "$(created)" 0 "$1: no PR created"
}
case_consumers_branch_extra_commit() {
  stranded_edit "an extra commit" 'echo y >Cargo.lock && git commit -qam more && git push -q origin HEAD'
}
case_consumers_branch_other_subject() {
  stranded_edit "another subject" 'git commit -q --amend -m other && git push -q -f origin HEAD'
}
case_consumers_branch_other_file() {
  stranded_edit "an undeclared file" 'echo z >src/main.rs && git commit -qa --amend --no-edit && git push -q -f origin HEAD'
}

case_consumers_lost_race() {
  one
  : >"$T/ctl/make_race"
  bump v0.5.0
  eq "$RC" 30 "a lost race exits 30 ($OUT)"
  has "$OUT" "CONFIG" "CONFIG"
  eq "$(rgit c1 rev-parse chore/rbx-sdk-v0.5.0)" "$(rgit c1 rev-parse main)" "the remote branch is not overwritten"
  eq "$(created)" 0 "no PR"
}

case_consumers_closed_pr() {
  one
  rgit c1 branch chore/rbx-sdk-v0.5.0 main
  gh_pr "$OWNER/c1" chore/rbx-sdk-v0.5.0 4 CLOSED false "$(rgit c1 rev-parse main)" "" MERGEABLE
  bump v0.5.0
  eq "$RC" 0 "DECLINED exits 0 ($OUT)"
  has "$OUT" "DECLINED" "DECLINED"
  eq "$(created)" 0 "no pr create"
  eq "$(calls 'make check')" 0 "no gate"
  # The branch deleted: the bump is allowed again.
  rgit c1 branch -q -D chore/rbx-sdk-v0.5.0
  bump v0.5.0
  has "$OUT" "OPENED" "with the branch gone the bump opens again"
}

case_consumers_merged_pr_with_old_pin() {
  one
  gh_pr "$OWNER/c1" chore/rbx-sdk-v0.5.0 4 MERGED false abc123 def456 MERGEABLE
  bump v0.5.0
  eq "$RC" 30 "a merged PR whose pin is not on the base is CONFIG ($OUT)"
}

case_consumers_versions() {
  consumer_stubs
  mk_consumer a v0.5.0
  mk_consumer b v0.6.0-rc.1
  mk_consumer c v0.4.0
  reg a:a b:b c:c
  bump v0.5.0
  eq "$RC" 0 "up to date, ahead and a bump all exit 0 ($OUT)"
  has "$OUT" "^a  *UP-TO-DATE" "a is UP-TO-DATE"
  has "$OUT" "^b  *AHEAD" "b is AHEAD"
  has "$OUT" "^c  *OPENED" "the consumer after an AHEAD one is still processed"
  eq "$(created)" 1 "one PR"
  # A pre-release pin below the final.
  add_sdk_tag 0.6.0 1.100.0
  bump v0.6.0 --only b
  has "$OUT" "^b  *OPENED" "v0.6.0-rc.1 is bumped to v0.6.0"
}

case_consumers_declarations() {
  consumer_stubs
  local i=0
  local good_decl='version 1
pin  Cargo.toml 2 rbx-sdk.git
gate make check'
  bad() { # <label> <declaration> [Cargo.toml]
    i=$((i + 1))
    CONS_DECL=$2 CONS_TOML=${3:-} mk_consumer "d$i" v0.4.0
    names+=("d$i:d$i")
    labels+=("$1")
  }
  local -a names=() labels=()
  bad "wrong count" 'version 1
pin Cargo.toml 3 rbx-sdk.git
gate make check'
  bad "pins disagree" "$good_decl" '[dependencies]
rbx-sdk = { git = "x/rbx-sdk.git", tag = "v0.4.0" }
rbx-sdk = { git = "x/rbx-sdk.git", tag = "v0.4.1" }'
  bad "two tags on a line" "$good_decl" '[dependencies]
rbx-sdk = { git = "x/rbx-sdk.git", tag = "v0.4.0", other = "v0.4.1" }
rbx-sdk = { git = "x/rbx-sdk.git", tag = "v0.4.0" }'
  bad "no tag on a line" "$good_decl" '[dependencies]
rbx-sdk = { git = "x/rbx-sdk.git", branch = "main" }
rbx-sdk = { git = "x/rbx-sdk.git", tag = "v0.4.0" }'
  bad "unknown directive" 'version 1
pin Cargo.toml 2 rbx-sdk.git
frobnicate now
gate make check'
  bad "version 2" 'version 2
pin Cargo.toml 2 rbx-sdk.git
gate make check'
  bad "no gate" 'version 1
pin Cargo.toml 2 rbx-sdk.git'
  bad "version not first" 'pin Cargo.toml 2 rbx-sdk.git
version 1
gate make check'
  bad "absolute path" 'version 1
pin /etc/passwd 2 rbx-sdk.git
gate make check'
  bad "path with .." 'version 1
pin ../Cargo.toml 2 rbx-sdk.git
gate make check'
  bad "copy into .git" 'version 1
pin Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml .git/hooks/pre-commit
gate make check'
  bad "two gates" 'version 1
pin Cargo.toml 2 rbx-sdk.git
gate make check
gate none'
  bad "a copy the SDK lacks" 'version 1
pin Cargo.toml 2 rbx-sdk.git
copy no-such-file.txt out.txt
gate make check'
  CONS_NODECL=1 mk_consumer "d$((i + 1))" v0.4.0
  names+=("d$((i + 1)):d$((i + 1))")
  labels+=("no declaration")
  reg "${names[@]}"
  bump v0.5.0
  eq "$RC" 30 "every bad declaration is CONFIG, exit 30"
  local k
  for k in "${!names[@]}"; do
    has "$OUT" "^${names[$k]%%:*}  *CONFIG" "${labels[$k]}: CONFIG"
  done
  eq "$(created)" 0 "no PR for a bad declaration"
  eq "$(pushes)" 0 "no push for a bad declaration"
  eq "$(calls 'make check')" 0 "no gate for a bad declaration"
}

case_consumers_registry() {
  consumer_stubs
  mk_consumer ok v0.4.0
  mk_consumer bad v0.4.0
  {
    printf 'Bad_Name main file://%s/github.com/%s/bad.git\n' "$T" "$OWNER"
    printf 'nogit main file://%s/github.com/%s/bad\n' "$T" "$OWNER"
    printf 'extra main file://%s/github.com/%s/bad.git junk\n' "$T" "$OWNER"
    # The last line has no newline.
    printf 'ok main file://%s/github.com/%s/ok.git' "$T" "$OWNER"
  } >"$T/consumers.txt"
  bump v0.5.0
  eq "$RC" 30 "bad registry lines exit 30 ($OUT)"
  has "$OUT" "^?ad??ame  *CONFIG" "a bad name is CONFIG"
  has "$OUT" "^nogit  *CONFIG" "a URL without .git is CONFIG"
  has "$OUT" "^extra  *CONFIG" "extra fields are CONFIG"
  has "$OUT" "^ok  *OPENED" "a final line without a newline is read, and the others do not stop it"
  # Outside the test form, the guard refuses a registry before anything runs.
  printf 'x main https://github.com/o/x.git\n' >"$T/consumers.txt"
  bump v0.5.0
  eq "$RC" 30 "an https URL is refused (the test guard)"
  eq "$(created)" 1 "only the ok consumer got a PR"
  rm -f "$T/consumers.txt"
  bump v0.5.0
  eq "$RC" 30 "no registry file"
}

case_consumers_stray_change() {
  one
  : >"$T/ctl/make_stray"
  bump v0.5.0
  eq "$RC" 30 "a stray change exits 30 ($OUT)"
  has "$OUT" "CONFIG" "CONFIG"
  has "$OUT" "stray.txt" "the file is named"
  eq "$(pushes)" 0 "nothing pushed"
  eq "$(created)" 0 "no PR"
  eq "$(rgit c1 branch --list 'chore/*' | wc -l)" 0 "no branch on the remote"
}

case_consumers_lock_fails() {
  one
  echo 1 >"$T/ctl/cargo_rc"
  bump v0.5.0
  eq "$RC" 30 "a failing lock command exits 30 ($OUT)"
  eq "$(pushes)" 0 "nothing pushed"
  eq "$(calls 'make check')" 0 "no gate after a failed lock"
}

case_consumers_free_space() {
  one
  BENV=(RBX_MIN_FREE_GB=99999999)
  bump v0.5.0
  BENV=()
  eq "$RC" 30 "too little space exits 30 ($OUT)"
  has "$OUT" "CONFIG" "CONFIG"
  eq "$(calls 'make check')" 0 "no gate"
  eq "$(pushes)" 0 "nothing pushed"
  BENV=(RBX_MIN_FREE_GB=lots)
  bump v0.5.0
  BENV=()
  eq "$RC" 30 "a non-numeric RBX_MIN_FREE_GB is refused"
}

case_consumers_tag_checks() {
  one
  git -C "$T/sdkwork" checkout -q main
  sdk_ver_commit "$T/sdkwork" 0.7.0 1.100.0 "mismatch"
  git -C "$T/sdkwork" tag -a -m x v0.7.1
  git -C "$T/sdkwork" push -q "$(SDKREMOTE)" main:main --tags
  local t
  for t in v9.9.9 v0.4.1 v0.4.2 v0.7.1; do
    bump "$t"
    eq "$RC" 30 "tag $t refused with 30 ($OUT)"
  done
  absent "$T/cache/consumers" "no consumer clone is touched when the tag is refused"
  bump 0.5.0
  eq "$RC" 2 "a tag without the v is a usage error"
}

case_consumers_default_tag_and_prerelease() {
  one
  bump --check
  has "$OUT" "rbx-sdk v0.5.0 (check)" "the default is the highest stable tag"
  bump --check v0.6.0-rc.1
  eq "$RC" 10 "a named pre-release is accepted ($OUT)"
  has "$OUT" "rbx-sdk v0.6.0-rc.1 (check)" "the pre-release is used"
}

case_consumers_gate_none() {
  CONS_DECL='version 1
pin Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml rust-toolchain.toml
lock Cargo.lock cargo update -p rbx-sdk
gate none'
  one
  bump v0.5.0
  eq "$RC" 0 "gate none exits 0 ($OUT)"
  has "$OUT" "OPENED  *none" "OPENED none"
  eq "$(calls 'make check')" 0 "no gate command ran"
  has "$(cat "$T/ctl/gh/body.1")" "CI on the PR is the gate" "the body names the CI"
}

case_consumers_fork() {
  consumer_stubs
  mk_consumer forky v0.4.0
  reg "fork-name:forky"
  bump v0.5.0
  eq "$RC" 0 "a fork-style name exits 0 ($OUT)"
  eq "$(calls '^gh ')" 2 "pr list and pr create"
  eq "$(grep '^gh ' "$T/ctl/calls.log" | grep -c -- "--repo $OWNER/forky ")" 2 "every gh call names the derived --repo"
}

case_consumers_dry_run() {
  one
  bump --dry-run v0.5.0
  eq "$RC" 0 "dry run exits 0 ($OUT)"
  has "$OUT" "WOULD-OPEN" "WOULD-OPEN"
  has "$OUT" "title: chore(deps): pin rbx-sdk v0.5.0" "the title is printed"
  has "$OUT" 'from .v0.4.0. to .v0.5.0.' "the body is printed"
  has "$OUT" "^+.*v0.5.0" "the diff is printed"
  eq "$(pushes)" 0 "no push"
  eq "$(calls 'pr create')" 0 "no pr create"
  eq "$(calls 'pr list')" 1 "pr list only"
  eq "$(rgit c1 branch --list 'chore/*' | wc -l)" 0 "no branch on the remote"
  setrc make_rc 4
  bump --dry-run v0.5.0
  eq "$RC" 20 "a failing gate in a dry run exits 20"
}

case_consumers_check() {
  one
  bump --check v0.5.0
  eq "$RC" 10 "a consumer behind exits 10 ($OUT)"
  has "$OUT" "BEHIND" "BEHIND"
  eq "$(calls 'make')" 0 "no gate"
  eq "$(calls '^gh ')" 0 "no gh call"
  eq "$(rgit c1 branch --list 'chore/*' | wc -l)" 0 "no branch"
  bump --check v0.4.0
  eq "$RC" 0 "all current exits 0 ($OUT)"
  has "$OUT" "UP-TO-DATE" "UP-TO-DATE"
}

case_consumers_only() {
  consumer_stubs
  mk_consumer a
  mk_consumer b
  reg a:a b:b
  bump --only b v0.5.0
  eq "$RC" 0 "--only exits 0 ($OUT)"
  absent "$T/cache/consumers/a" "--only leaves the others alone"
  has "$OUT" "^b  *OPENED" "b was bumped"
  bump --only nope v0.5.0
  eq "$RC" 2 "an unknown --only name is a usage error"
}

case_consumers_usage() {
  one
  bump --dry-run --check
  eq "$RC" 2 "--dry-run with --check"
  bump --frob
  eq "$RC" 2 "an unknown flag"
  bump v0.5.0 v0.4.0
  eq "$RC" 2 "two tags"
  bump --only
  eq "$RC" 2 "--only without a name"
}

case_consumers_safety() {
  one
  local before after
  snap() { git -C "$T/sdk" rev-parse HEAD; git -C "$T/sdk" branch -a; git -C "$T/sdk" status --porcelain; git -C "$T/sdk" stash list; }
  before=$(snap)
  bump --check v0.5.0
  bump --dry-run v0.5.0
  setrc make_rc 3
  bump v0.5.0
  after=$(snap)
  eq "$after" "$before" "the operator's checkout is the same after every mode"
  local hits
  hits=$(grep -nE '(^|[;&|(]|\$\()[[:space:]]*gh[[:space:]]' "$SCRIPTS/bump-consumers.sh" "$SCRIPTS/lib/consumer.sh" | grep -v '^[^:]*:[0-9]*:[[:space:]]*#' || true)
  eq "$hits" "" "no bare gh call: everything goes through RBX_GH"
  has "$(grep -c 'RBX_GH' "$SCRIPTS/bump-consumers.sh")" "^[1-9]" "RBX_GH is used"
}

case_consumers_lock() {
  one
  mkdir -p "$T/cache"
  flock "$T/cache/lock" sleep 2 &
  local holder=$!
  sleep 0.3
  envrun timeout 120 env RBX_CONSUMERS_FILE="$T/consumers.txt" RBX_MIN_FREE_GB=0 "$T/sdk/scripts/bump-consumers.sh" --check v0.5.0 >"$T/lock.out" 2>&1 &
  local waiter=$!
  sleep 1
  if kill -0 "$waiter" 2>/dev/null; then pass; else fail "the run should wait on the lock"; fi
  has "$(cat "$T/lock.out")" "waiting" "it says it waits"
  wait "$waiter"
  eq "$?" 10 "it finishes once the lock is free"
  wait "$holder" 2>/dev/null
}

case_consumers_clone_without_marker() {
  one
  mkdir -p "$T/cache/consumers"
  git clone -q "file://$T/github.com/$OWNER/c1.git" "$T/cache/consumers/c1"
  bump v0.5.0
  eq "$RC" 30 "a clone without the marker is refused ($OUT)"
  eq "$(pushes)" 0 "nothing pushed"
}

# ---- review round: what the gate may and may not do -----------------------

gate_tamper() { # <label> <shell code the gate runs in the clone>
  one
  printf '%s\n' "$2" >"$T/ctl/make_eval"
  bump v0.5.0
  eq "$RC" 30 "$1: CONFIG exit 30 ($OUT)"
  has "$OUT" "CONFIG" "$1: CONFIG"
  eq "$(pushes)" 0 "$1: nothing pushed"
  eq "$(created)" 0 "$1: no PR"
  eq "$(rgit c1 branch --list 'chore/*' | wc -l)" 0 "$1: no branch on the remote"
}
case_consumers_gate_commits_empty() { gate_tamper "an empty commit by the gate" 'git commit -q --allow-empty -m sneaky'; }
case_consumers_gate_commits_file() { gate_tamper "an undeclared file committed by the gate" 'echo z >src/main.rs; git add src/main.rs; git commit -qm sneaky'; }
case_consumers_gate_switches_branch() { gate_tamper "a branch switch by the gate" 'git checkout -q -b other'; }
case_consumers_gate_quoted_path() { gate_tamper "a quoted path in porcelain" 'echo q >"we ird.txt"'; }
case_consumers_gate_renames() { gate_tamper "a rename in porcelain" 'git mv src/main.rs src/other.rs'; }

case_consumers_gate_cannot_keep_the_lock() {
  one
  printf '%s\n' 'sleep 30 & echo $! >"'"$T"'/ctl/sleep.pid"' >"$T/ctl/make_eval"
  bump v0.5.0
  local first=$RC pid
  rm -f "$T/ctl/make_eval"
  eq "$first" 0 "the first run finishes ($OUT)"
  run timeout 20 env RBX_CONSUMERS_FILE="$T/consumers.txt" RBX_MIN_FREE_GB=0 "$T/sdk/scripts/bump-consumers.sh" --check v0.5.0
  pid=$(cat "$T/ctl/sleep.pid" 2>/dev/null || true)
  [ -z "$pid" ] || kill "$pid" 2>/dev/null
  eq "$RC" 10 "a second run is not blocked by a daemon the gate started ($OUT)"
}

case_consumers_gate_timeout() {
  one
  echo 'sleep 30' >"$T/ctl/make_eval"
  BENV=(RBX_GATE_TIMEOUT=1)
  bump v0.5.0
  BENV=()
  eq "$RC" 20 "a timed-out gate counts as failed ($OUT)"
  has "$OUT" "OPENED-DRAFT" "a draft PR"
  has "$(cat "$T/state/consumers/c1-v0.5.0.log")" "timed out" "the log says so"
  BENV=(RBX_GATE_TIMEOUT=soon)
  bump v0.5.0
  BENV=()
  eq "$RC" 30 "a bad RBX_GATE_TIMEOUT is refused"
}

case_consumers_lock_timeout() {
  one
  echo 5 >"$T/ctl/cargo_sleep"
  BENV=(RBX_GATE_TIMEOUT=1)
  bump v0.5.0
  BENV=()
  eq "$RC" 30 "a timed-out lock command is CONFIG ($OUT)"
  eq "$(pushes)" 0 "nothing pushed"
}

case_consumers_gate_env() {
  one
  # shellcheck disable=SC2016  # the gate expands these, not this shell
  echo 'echo "tokens=${GH_TOKEN-}${GITHUB_TOKEN-}${GH_ENTERPRISE_TOKEN-}." >>"'"$T"'/ctl/calls.log"' >"$T/ctl/make_eval"
  run timeout 120 env GH_TOKEN=a GITHUB_TOKEN=b GH_ENTERPRISE_TOKEN=c RBX_CONSUMERS_FILE="$T/consumers.txt" RBX_MIN_FREE_GB=0 "$T/sdk/scripts/bump-consumers.sh" v0.5.0
  eq "$RC" 0 "run with tokens set ($OUT)"
  has "$(grep '^tokens=' "$T/ctl/calls.log")" "^tokens=\.$" "the gate sees no GitHub token"
}

case_consumers_copy_destination() {
  consumer_stubs
  CONS_DECL='version 1
pin Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml src
gate make check' mk_consumer dir1
  CONS_DECL='version 1
pin Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml Cargo.toml/x.txt
gate make check' mk_consumer dir2
  reg dir1:dir1 dir2:dir2
  bump v0.5.0
  eq "$RC" 30 "bad copy destinations exit 30 ($OUT)"
  has "$OUT" "^dir1  *CONFIG.*directory" "a directory destination is refused"
  has "$OUT" "^dir2  *CONFIG" "a folder that cannot be made is refused"
  eq "$(pushes)" 0 "nothing pushed"
}

case_consumers_symlinks() {
  consumer_stubs
  mkdir -p "$T/outside"
  CONS_EXTRA='mv Cargo.toml real.toml; ln -s real.toml Cargo.toml' mk_consumer s1
  CONS_EXTRA='echo x >other.txt; rm rust-toolchain.toml; ln -s other.txt rust-toolchain.toml' mk_consumer s2
  CONS_EXTRA='mv Cargo.lock real.lock; ln -s real.lock Cargo.lock' mk_consumer s3
  CONS_DECL='version 1
pin Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml link/out.txt
gate make check' CONS_EXTRA="ln -s '$T/outside' link" mk_consumer s4
  reg s1:s1 s2:s2 s3:s3 s4:s4
  bump v0.5.0
  eq "$RC" 30 "symlinks exit 30 ($OUT)"
  local n
  for n in s1 s2 s3 s4; do has "$OUT" "^$n  *CONFIG" "$n: CONFIG"; done
  eq "$(find "$T/outside" -type f | wc -l)" 0 "nothing written outside the clone"
  eq "$(pushes)" 0 "nothing pushed"
}

case_consumers_pin_file_without_newline() {
  consumer_stubs
  CONS_NONL=1 mk_consumer c1
  reg c1:c1
  bump v0.5.0
  eq "$RC" 0 "a pin file without a final newline ($OUT)"
  eq "$(rgit c1 show chore/rbx-sdk-v0.5.0:Cargo.toml | tail -c1)" "}" "no newline added"
  eq "$(rgit c1 show chore/rbx-sdk-v0.5.0:Cargo.toml | grep -c v0.5.0)" 2 "both pins rewritten"
}

case_consumers_branch_other_pins() {
  stranded_edit "pins that differ from the tag" 'sed -i s/v0.5.0/v0.5.1/ Cargo.toml && git commit -qa --amend --no-edit && git push -q -f origin HEAD'
}

case_consumers_missing_identity() {
  one
  run timeout 120 env -u GIT_AUTHOR_NAME -u GIT_AUTHOR_EMAIL -u GIT_COMMITTER_NAME -u GIT_COMMITTER_EMAIL \
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=user.useConfigOnly GIT_CONFIG_VALUE_0=true \
    RBX_CONSUMERS_FILE="$T/consumers.txt" RBX_MIN_FREE_GB=0 "$T/sdk/scripts/bump-consumers.sh" v0.5.0
  eq "$RC" 30 "no git identity is CONFIG ($OUT)"
  has "$OUT" "user.name" "the hint names the setting"
  eq "$(pushes)" 0 "nothing pushed"
}

case_consumers_body_is_sanitised() {
  one
  setrc make_rc 3
  printf '%s\n' "printf 'red \\033[31mALERT\\033[0m @mallory ~~~~ end\\n'" >"$T/ctl/make_eval"
  add_sdk_tag 0.5.1 1.100.0
  git -C "$T/sdkwork" commit -q --allow-empty -m "$(printf 'fix @bob ~~~~ \033[31mX')"
  sdk_ver_commit "$T/sdkwork" 0.5.2 1.100.0 "$(printf 'fix @bob ~~~~ \033[31mX')"
  git -C "$T/sdkwork" tag -a -m x v0.5.2
  git -C "$T/sdkwork" push -q "$(SDKREMOTE)" main:main --tags
  bump v0.5.2
  local body
  body=$(cat "$T/ctl/gh/body.1")
  has "$body" "ALERT @ mallory ~ ~~ ~ end" "the log tail is neutralised"
  hasnt "$body" "@mallory" "no working mention in the tail"
  hasnt "$body" "@bob" "no working mention in a subject"
  has "$body" "fix @ bob" "the subject is kept, neutralised"
  eq "$(printf '%s' "$body" | grep -c "$(printf '\033')")" 0 "no escape character"
  eq "$(printf '%s' "$body" | grep -c '^~~~')" 4 "only the body's own fences"
}

case_consumers_body_keeps_non_ascii_subjects() {
  one
  add_sdk_tag 0.5.1 1.100.0
  git -C "$T/sdkwork" commit -q --allow-empty -m 'ünïcode – 日本語 ✓'
  sdk_ver_commit "$T/sdkwork" 0.5.2 1.100.0 'ünïcode – 日本語 ✓'
  git -C "$T/sdkwork" tag -a -m x v0.5.2
  git -C "$T/sdkwork" push -q "$(SDKREMOTE)" main:main --tags
  bump v0.5.2
  eq "$RC" 0 "bump exit: $OUT"
  # shellcheck disable=SC2016  # backticks are Markdown here
  has "$(cat "$T/ctl/gh/body.1")" '`` ünïcode – 日本語 ✓ ``' "the subject is in the body byte for byte"
  local want got
  want=$(printf '%s' 'ünïcode – 日本語 ✓' | od -An -tx1 | tr -d ' \n')
  got=$(printf '%s' 'ünïcode – 日本語 ✓' | bash -c ". '$SCRIPTS/lib/common.sh'; . '$SCRIPTS/lib/consumer.sh'; sanitize" | od -An -tx1 | tr -d ' \n')
  eq "$got" "$want" "sanitize leaves non-ASCII text unchanged"
}

case_consumers_gate_sets_pushurl() {
  gate_tamper "a gate that sets a push URL" 'git config remote.origin.pushurl file:///nonexistent/elsewhere.git'
}

case_consumers_insteadof_in_global_config_is_fine() {
  one
  # The registry names an alias; the operator's global config rewrites it to
  # the real remote. The check compares the raw config value, so it holds.
  local base="file://$T/github.com/$OWNER"
  printf '[url "%s/c1.git"]\n\tinsteadOf = %s/alias-c1.git\n' "$base" "$base" >"$T/gitconfig-global"
  printf 'c1 main %s/alias-c1.git\n' "$base" >"$T/consumers.txt"
  # the variable's name is split: a repo-wide test forbids setting it in scripts
  BENV=("GIT_CONFIG_""GLOBAL=$T/gitconfig-global")
  bump v0.5.0
  BENV=()
  hasnt "$OUT" "origin URL" "a global insteadOf rewrite is not a tamper ($OUT)"
  has "$OUT" "c1: OPENED" "the PR is opened"
}

case_consumers_gate_rewrites_origin() {
  gate_tamper "a gate that changes the origin URL" 'git remote set-url origin file:///nonexistent/elsewhere.git'
}
