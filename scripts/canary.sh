#!/usr/bin/env bash
# Build this workspace against newer upstream releases and golden-test them.
#   canary.sh [--no-sync] [--only <ref>]
# Exit: 0 CLEAN (or nothing to test), 10 CHANGED, 20 BROKEN, 30 configuration
# or infrastructure. See docs/upstream-tracking.md.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib/common.sh
. "$SCRIPT_DIR/lib/common.sh"

SYNC=1
ONLY=""
while [ $# -gt 0 ]; do
  case $1 in
    --no-sync) SYNC=0 ;;
    --only)
      [ $# -ge 2 ] || die 2 "--only needs a ref"
      ONLY=$2
      shift
      ;;
    *) die 2 "usage: canary.sh [--no-sync] [--only <ref>]" ;;
  esac
  shift
done

acquire_lock
UP=$(upstream_dir)
CANARY_STATE=$RBX_STATE_DIR/canary
CANARY_CACHE=$RBX_CACHE_DIR/canary
[[ $RBX_CANARY_MAX_TARGET_GB =~ ^[0-9]+(\.[0-9]+)?$ ]] ||
  die 30 "RBX_CANARY_MAX_TARGET_GB is '$RBX_CANARY_MAX_TARGET_GB', not a number of GB"
mkdir -p "$CANARY_STATE" "$CANARY_CACHE" "$RBX_CACHE_DIR/tmp"
# Sweep temp trees a killed run (SIGKILL, power loss) left behind.
find "$RBX_CACHE_DIR/tmp" -maxdepth 1 -name 'canary.*' -mmin +1440 -exec rm -rf {} + 2>/dev/null || true
WORK=$(mktemp -d "$RBX_CACHE_DIR/tmp/canary.XXXXXX")
mkdir -p "$WORK/res"

# Every candidate changes the crate hashes, so one toolchain's target dir grows
# without limit. Remove, whole, each target-* dir above RBX_CANARY_MAX_TARGET_GB
# (du in KiB, symlinks not followed); the next build refills it from the
# compile cache.
cap_targets() {
  local d kib cap_kib
  cap_kib=$(awk -v g="$RBX_CANARY_MAX_TARGET_GB" 'BEGIN { printf "%d", g * 1048576 }')
  for d in "$CANARY_CACHE"/target-*; do
    { [ -d "$d" ] && [ ! -L "$d" ]; } || continue
    kib=$(du -sk "$d" 2>/dev/null | cut -f1) || continue
    [[ $kib =~ ^[0-9]+$ ]] || continue
    if [ "$kib" -gt "$cap_kib" ]; then
      log "removing $d (${kib} KiB, above RBX_CANARY_MAX_TARGET_GB=$RBX_CANARY_MAX_TARGET_GB)"
      rm -rf "$d"
    fi
  done
}
cap_targets

# shellcheck disable=SC2329  # called through the EXIT trap
cleanup() {
  local rc=$?
  rm -rf "$WORK"
  # Not when a signal ends the run: a cargo still running may be writing there.
  case $rc in 129 | 130 | 143) ;; *) cap_targets ;; esac
  # Keep the newest RBX_CANARY_KEEP_TARGETS target dirs (one per toolchain).
  find "$CANARY_CACHE" -maxdepth 1 -name 'target-*' -printf '%T@ %p\n' 2>/dev/null |
    sort -rn | tail -n +$((RBX_CANARY_KEEP_TARGETS + 1)) | cut -d' ' -f2- |
    xargs -r rm -rf
}
trap cleanup EXIT
trap 'exit 143' TERM INT HUP

if [ "$SYNC" -eq 1 ]; then
  "$SCRIPT_DIR/mirror-sync.sh"
fi
[ -d "$UP" ] || die 30 "no upstream clone at $UP (run scripts/mirror-sync.sh)"

# ---- facts about the pin and the checkout -------------------------------

read -r PIN_KIND PIN_VAL < <(pin_of "$RBX_ROOT") || true
[ -n "${PIN_VAL:-}" ] || die 30 "cannot read the upstream pin from Cargo.toml"
PIN_COMMIT=$(git -C "$UP" rev-parse -q --verify "$PIN_VAL^{commit}") ||
  die 30 "the pin $PIN_VAL is not in the upstream clone"
PIN_CHANNEL=$(git -C "$RBX_ROOT" show HEAD:rust-toolchain.toml |
  sed -nE 's/^channel *= *"([^"]*)".*/\1/p' | head -n1)
SDK_SHA=$(git -C "$RBX_ROOT" rev-parse HEAD) # shown to people; never part of a key

sha() { sha256sum | cut -d' ' -f1; }

# What can change a build or a verdict: the committed content of these paths
# (git tree/blob ids of HEAD, the same source `archive_to` builds from), plus
# the canary's own logic. A docs-only commit leaves the key alone.
SDK_INPUT_PATHS=(crates tools Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml
  scripts/canary.sh scripts/lib)
# Uncommitted edits to those paths would not be built (the build reads HEAD)
# but would change the logic that runs: the verdict would be filed under the
# wrong key. Refuse rather than cache it. A `git status` that fails says
# nothing about the inputs: refuse that too.
if ! dirty=$(git -C "$RBX_ROOT" status --porcelain --untracked-files=no -- "${SDK_INPUT_PATHS[@]}" 2>"$WORK/status.err"); then
  err=$(head -n1 "$WORK/status.err")
  die 30 "cannot check the canary's inputs for uncommitted changes: git status failed in $RBX_ROOT${err:+ ($err)}"
fi
if [ -n "$dirty" ]; then
  die 30 "uncommitted changes in the canary's inputs (${SDK_INPUT_PATHS[*]}); commit or stash them"
fi
SDK_KEY=$(
  for p in "${SDK_INPUT_PATHS[@]}"; do
    printf '%s %s\n' "$p" "$(git -C "$RBX_ROOT" rev-parse -q --verify "HEAD:$p" 2>/dev/null || echo -)"
  done | sha
)

# ---- candidates ----------------------------------------------------------

CAND_REF=()
CAND_COMMIT=()
CAND_ADV=()
declare -A SEEN=()

add_cand() { # <label> <git ref> <advisory 0|1>
  local c
  c=$(git -C "$UP" rev-parse -q --verify "$2^{commit}") || return 0
  [ "$c" != "$PIN_COMMIT" ] || return 0
  [ -z "${SEEN[$c]:-}" ] || return 0
  SEEN[$c]=1
  CAND_REF+=("$1")
  CAND_COMMIT+=("$c")
  CAND_ADV+=("$3")
}

descends() { git -C "$UP" merge-base --is-ancestor "$PIN_COMMIT" "$1"; }

if [ -n "$ONLY" ]; then
  # `--only dev` is the branch the nightly tests (never a tag named dev), and
  # keeps dev's own record and mail rule (the candidate loop tells dev by its
  # label); like every `--only` candidate it sets the exit code.
  only_ref=$ONLY
  [ "$ONLY" != dev ] || only_ref=refs/heads/dev
  git -C "$UP" rev-parse -q --verify "$only_ref^{commit}" >/dev/null ||
    die 30 "--only: $ONLY is not in the upstream clone"
  [ "$(git -C "$UP" rev-parse "$only_ref^{commit}")" != "$PIN_COMMIT" ] ||
    die 30 "--only: $ONLY is the pin itself; nothing to compare"
  add_cand "$ONLY" "$only_ref" 0
else
  tags=$(git -C "$UP" for-each-ref --format='%(refname:strip=2)' refs/tags |
    grep -E '^(triode-)?v[0-9]' | sort -V || true)
  adv_tags=()
  while read -r t; do
    [ -n "$t" ] || continue
    c=$(git -C "$UP" rev-parse -q --verify "$t^{commit}") || continue
    if descends "$c"; then
      add_cand "$t" "$t" 0
    else
      case $t in triode-v*) adv_tags+=("$t") ;; esac # older v* lines are ignored
    fi
  done <<<"$tags"
  for t in "${adv_tags[@]}"; do add_cand "$t" "$t" 1; done
  if git -C "$UP" rev-parse -q --verify refs/heads/dev >/dev/null; then
    dc=$(git -C "$UP" rev-parse refs/heads/dev)
    if descends "$dc"; then add_cand dev refs/heads/dev 1; fi
  fi
fi

# ---- verdict cache -------------------------------------------------------

VERDICTS=$CANARY_STATE/verdicts.tsv
touch "$VERDICTS"
cache_get() { awk -F'\t' -v k="$1" '$1 == k { print $2 "\t" $3; exit }' "$VERDICTS"; }
cache_put() { printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" >>"$VERDICTS"; }

# Last verdict of the advisory dev HEAD. Absent file: seeded from the newest
# dev line in the verdict cache, so an existing verdict is not mailed twice.
DEV_LAST=$CANARY_STATE/dev-last
DEV_NEW=""
dev_last() {
  if [ -f "$DEV_LAST" ]; then
    cat "$DEV_LAST"
  else
    awk -F'\t' '$4 == "dev" { v = $2 } END { print v }' "$VERDICTS"
  fi
}

# Stable release tags whose CLEAN verdict was mailed (`<tag>\t<commit>`),
# written after the send. Absent file: seeded from the CLEAN v* verdicts
# already in the cache, so an upgrade does not mail old verdicts.
CLEAN_MAILED=$CANARY_STATE/clean-mailed.tsv
if [ ! -f "$CLEAN_MAILED" ]; then
  awk -F'\t' '$2 == "CLEAN" && $4 ~ /^v[0-9]/ { print $4 "\tseeded" }' "$VERDICTS" >"$CLEAN_MAILED"
fi
CLEAN_NEW=()
CLEAN_TAGS=()

# Last verdict seen per release candidate (not dev): `<ref>\t<commit>\t<verdict>`,
# appended, the last line of a ref wins. A CHANGED or BROKEN mail goes out only
# when the verdict or the ref's commit (a moved tag) differs from it, so a
# re-test after an SDK change does not repeat a mail. Written after the send.
# Absent file: seeded from the newest cached verdict of each ref, at the ref's
# current commit, so an upgrade does not mail old verdicts.
REC_FILE=$CANARY_STATE/mailed.tsv
if [ ! -f "$REC_FILE" ]; then
  : >"$REC_FILE.new"
  while IFS=$'\t' read -r r v; do
    rc=$(git -C "$UP" rev-parse -q --verify "$r^{commit}") || continue
    printf '%s\t%s\t%s\n' "$r" "$rc" "$v" >>"$REC_FILE.new"
  done < <(awk -F'\t' '$4 != "" && $4 != "control" && $4 != "dev" { v[$4] = $2 } END { for (r in v) print r "\t" v[r] }' "$VERDICTS")
  mv "$REC_FILE.new" "$REC_FILE"
fi
rec_get() { awk -F'\t' -v k="$1" '$1 == k { c = $2; v = $3 } END { if (c != "") print c "\t" v }' "$REC_FILE"; }
REC_NEW=()

# ---- building ------------------------------------------------------------

BASELINE_HASH=""
# The golden sets compared: those with a baseline file for the pin, among
# SETS_KNOWN. `default` and `rbxport` are required; `library` (made from a
# frozen master.db copy) is compared when its baseline exists.
SETS_KNOWN=(default rbxport library)
SETS=()
if [ "${#CAND_REF[@]}" -gt 0 ]; then
  BDIR=$RBX_GOLDEN_DIR/baselines/$PIN_VAL
  if ! find "$BDIR" -maxdepth 1 -name '*.json' 2>/dev/null | grep -q .; then
    die 30 "no baseline for $PIN_VAL in $BDIR (make golden-baseline)"
  fi
  for set in "${SETS_KNOWN[@]}"; do
    if [ -f "$BDIR/$set.json" ]; then
      SETS+=("$set")
    else
      case $set in default | rbxport) die 30 "baseline $BDIR/$set.json is missing (make golden-baseline)" ;; esac
    fi
  done
  BASELINE_HASH=$(find "$BDIR" -maxdepth 1 -name '*.json' -print0 | sort -z | xargs -0 cat | sha)
fi

archive_to() { # <dir>
  mkdir -p "$1"
  git -C "$RBX_ROOT" archive HEAD | tar -x -C "$1"
}

# run_in_tree <tree> <channel> <logfile> <cmd...>
run_in_tree() {
  local tree=$1 chan=$2 logf=$3
  shift 3
  mkdir -p "$CANARY_CACHE/target-$chan"
  touch "$CANARY_CACHE/target-$chan"
  (cd "$tree" && CARGO_TARGET_DIR="$CANARY_CACHE/target-$chan" "$@") >>"$logf" 2>&1
}

fetch_deps() { # <tree> <channel> <logfile>: download every crate the lockfile needs
  local tries
  for tries in 1 2; do
    if run_in_tree "$1" "$2" "$3" cargo fetch --locked; then return 0; fi
  done
  return 1
}

ensure_toolchain() { # <channel> <logfile>
  # Exact name: "<channel>" or "<channel>-<host triple>", never a longer name.
  if rustup toolchain list 2>/dev/null |
    awk -v c="$1" '{ n = $1 } n == c || index(n, c "-") == 1 { f = 1 } END { exit !f }'; then
    return 0
  fi
  log "installing toolchain $1"
  rustup toolchain install "$1" --profile minimal >>"$2" 2>&1
}

# compare_sets <tree> <channel> <logfile> <label> <tag|file> <arg>
# Compares every set in SETS (the ones with a baseline); returns the worst exit code of rbx-golden
# (crash > 30 > 10 > 0). Results go to $WORK/res/<label>-<set>.json.
compare_sets() {
  local tree=$1 chan=$2 logf=$3 label=$4 mode=$5 arg=$6
  local set r rank worst=0 worst_rank=0 args
  for set in "${SETS[@]}"; do
    args=(--set "$set" --label "$label" --results-out "$WORK/res/$label-$set.json")
    if [ "$mode" = tag ]; then
      args+=(--baseline "$arg")
    else
      args+=(--baseline-file "$arg-$set.json")
    fi
    r=0
    run_in_tree "$tree" "$chan" "$logf" cargo run --locked -q -p rbx-golden -- compare "${args[@]}" || r=$?
    case $r in 0) rank=0 ;; 10) rank=1 ;; 30) rank=2 ;; *) rank=3 ;; esac
    if [ "$rank" -gt "$worst_rank" ]; then
      worst_rank=$rank
      worst=$r
    fi
  done
  return "$worst"
}

CONTROL_DONE=0
ensure_control() {
  [ "$CONTROL_DONE" -eq 0 ] || return 0
  local key tree logf r=0
  key=$(printf 'control %s %s %s' "$PIN_COMMIT" "$SDK_KEY" "$BASELINE_HASH" | sha)
  if [ -n "$(cache_get "$key")" ]; then
    CONTROL_DONE=1
    return 0
  fi
  logf=$CANARY_STATE/log-control.txt
  : >"$logf"
  tree=$WORK/control
  archive_to "$tree"
  ensure_toolchain "$PIN_CHANNEL" "$logf" || die 30 "cannot install toolchain $PIN_CHANNEL"
  fetch_deps "$tree" "$PIN_CHANNEL" "$logf" || die 30 "cannot fetch dependencies for the control build; see $logf"
  compare_sets "$tree" "$PIN_CHANNEL" "$logf" control tag "$PIN_VAL" || r=$?
  if [ "$r" -ne 0 ]; then
    tail -n 20 "$logf" >&2 || true
    die 30 "baseline stale or golden setup broken: the pinned build is not CLEAN against its own baseline (exit $r); see $logf"
  fi
  cache_put "$key" CLEAN "" control
  CONTROL_DONE=1
}

# eval_candidate <commit> <label>  ->  sets V (CLEAN CHANGED BROKEN CONFIG), CAUSE
V=""
CAUSE=""
LOGF=""
eval_candidate() {
  local commit=$1 label=$2 tree tree2 chan r=0 r2=0 r3=0
  V=BROKEN
  CAUSE=""
  LOGF=$CANARY_STATE/log-${label//\//_}.txt
  : >"$LOGF"
  tree=$WORK/cand-${label//\//_}
  archive_to "$tree"
  if ! pin_rewrite "$tree" "$UP" rev "$commit" 2>>"$LOGF"; then
    CAUSE="pin rewrite failed"
    return 0
  fi
  chan=$(channel_of "$tree")
  if ! ensure_toolchain "$chan" "$LOGF"; then
    # Infrastructure (network, disk): not the candidate's fault, retry next run.
    V=CONFIG
    CAUSE="toolchain $chan could not be installed"
    return 0
  fi
  local tries
  for tries in 1 2; do
    : >"$WORK/update.log"
    if run_in_tree "$tree" "$chan" "$WORK/update.log" cargo update -p rbl-analysis; then
      tries=ok
      break
    fi
  done
  cat "$WORK/update.log" >>"$LOGF"
  if [ "$tries" != ok ]; then
    if grep -qiE 'failed to fetch|could not resolve host|unable to access|connection (refused|timed out|reset)|ssh:|network' "$WORK/update.log"; then
      V=CONFIG
      CAUSE="network error while resolving dependencies"
    else
      CAUSE="dependency resolution failed"
    fi
    return 0
  fi
  # The SDK's pins test runs `cargo metadata --offline`, so every crate must be
  # in the cache first. A failed download is infrastructure, not the candidate.
  if ! fetch_deps "$tree" "$chan" "$LOGF"; then
    V=CONFIG
    CAUSE="network error while fetching dependencies"
    return 0
  fi
  if ! run_in_tree "$tree" "$chan" "$LOGF" cargo test --locked -p rbx-sdk; then
    CAUSE="cargo test failed"
    return 0
  fi
  # The rekordbox build runs the tag-read, library and pin tests: an upstream
  # change to what read_tags or the index returns fails them, an API rename
  # fails the build.
  if ! run_in_tree "$tree" "$chan" "$LOGF" cargo test --locked -p rbx-sdk --features rekordbox,test-support; then
    CAUSE="cargo test (rekordbox) failed"
    return 0
  fi
  # The write build: the library's own tests, the access tests, the edit
  # tests (add, field edits, removal, My Tags, playlists, artwork, with the
  # share guard and the image check, Reload Tag, cues, with the cue reads) and
  # the key-tag tests. An upstream change to what the import, the analysis
  # files, the key rows, a field edit, a removal, a My Tag, playlist, artwork
  # or cue edit, a reload or the key-tag writer look like fails them, and the
  # pins test names what moved (docs/library-edits.md, docs/tags.md). On
  # fixtures only.
  if ! run_in_tree "$tree" "$chan" "$LOGF" env RBXPORT_TEST=1 cargo test --locked -p rbx-sdk \
    --features rekordbox,test-support,write --lib --test write_access --test write_access_no_events \
    --test edit_add --test edit_add_no_events --test edit_names --test edit_upstream_pins \
    --test edit_track --test edit_track_no_events --test edit_delete --test edit_delete_no_events \
    --test schema_edit --test edit_my_tags --test edit_my_tags_no_events \
    --test edit_playlist --test edit_playlist_no_events --test library_share_check \
    --test library_artwork --test edit_artwork --test edit_artwork_no_events \
    --test edit_reload --test edit_reload_no_events --test library_cues --test edit_cue \
    --test edit_cue_no_events --test key_tag --test schema_tags; then
    CAUSE="cargo test (write: the library, access, edit and key-tag tests) failed"
    return 0
  fi
  # The write build's USB export tests: the selection, the preview, the
  # write and its read-back, the folder reads and the pins on upstream's
  # export. Upstream's export copies the DJ's settings from this machine's
  # rekordbox settings folder, so they run as the Makefile's test-usb runs
  # them: HOME and XDG_CONFIG_HOME an empty folder of the run's own (the
  # toolchain's homes kept), and RBX_SDK_USB_TESTS=1, without which they
  # skip. On fixtures and temp folders only. As there, the test binaries
  # are built first with the environment as it is: built with the empty
  # HOME, a compile wrapper that keeps state under HOME would write into it.
  local usb_home
  local -a usb_tests=(--features "rekordbox,test-support,write" --test usb_selection --test usb_preview
    --test usb_preview_no_events --test schema_usb --test usb_export --test usb_export_refusals
    --test usb_export_no_events --test usb_upstream_pins --test usb_reads --test usb_reads_no_events)
  if ! run_in_tree "$tree" "$chan" "$LOGF" cargo test --locked -p rbx-sdk "${usb_tests[@]}" --no-run; then
    CAUSE="cargo test (write: building the USB export tests) failed"
    return 0
  fi
  usb_home=$(mktemp -d "$WORK/home.XXXXXX")
  if ! run_in_tree "$tree" "$chan" "$LOGF" env CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
    RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" HOME="$usb_home" XDG_CONFIG_HOME="$usb_home/.config" \
    RBXPORT_TEST=1 RBX_SDK_USB_TESTS=1 cargo test --locked -p rbx-sdk "${usb_tests[@]}"; then
    CAUSE="cargo test (write: the USB export tests) failed"
    return 0
  fi
  compare_sets "$tree" "$chan" "$LOGF" "cand" tag "$PIN_VAL" || r=$?
  case $r in
    0) V=CLEAN ;;
    10) V=CHANGED ;;
    30)
      V=CONFIG
      CAUSE="golden configuration error"
      return 0
      ;;
    *)
      CAUSE="golden compare crashed (exit $r)"
      return 0
      ;;
  esac
  [ "$V" = CHANGED ] || return 0

  # Cause: code, toolchain, or both.
  if [ "$chan" = "$PIN_CHANNEL" ]; then
    CAUSE=code
    return 0
  fi
  tree2=$WORK/pin-on-cand
  archive_to "$tree2"
  if ! pin_rewrite "$tree2" "$UP" "$PIN_KIND" "$PIN_VAL" 2>>"$LOGF"; then
    CAUSE="undetermined (pin rewrite failed)"
    return 0
  fi
  cp "$tree/rust-toolchain.toml" "$tree2/rust-toolchain.toml"
  if ! fetch_deps "$tree2" "$chan" "$LOGF"; then
    CAUSE="undetermined (fetching dependencies failed)"
    return 0
  fi
  compare_sets "$tree2" "$chan" "$LOGF" pinon tag "$PIN_VAL" || r2=$?
  case $r2 in
    0) CAUSE=code ;;
    10)
      compare_sets "$tree" "$chan" "$LOGF" "cand-vs-pinon" file "$WORK/res/pinon" || r3=$?
      case $r3 in
        0) CAUSE=toolchain ;;
        10) CAUSE="code and toolchain" ;;
        *) CAUSE="undetermined (second compare exit $r3)" ;;
      esac
      ;;
    *) CAUSE="undetermined (pin on candidate toolchain: exit $r2)" ;;
  esac
}

# ---- run -----------------------------------------------------------------

PENDING=()
REPORT_LINES=()
MAIL_LINES=()
worst_rank=0 # 0 CLEAN 1 CHANGED 2 BROKEN
cfg_fail=0

for i in "${!CAND_REF[@]}"; do
  ref=${CAND_REF[$i]}
  commit=${CAND_COMMIT[$i]}
  adv=${CAND_ADV[$i]}
  key=$(printf 'cand %s %s %s' "$commit" "$SDK_KEY" "$BASELINE_HASH" | sha)
  hit=$(cache_get "$key")
  cached=0
  if [ -n "$hit" ]; then
    V=${hit%%$'\t'*}
    CAUSE=${hit#*$'\t'}
    cached=1
  else
    ensure_control
    log "testing $ref (${commit:0:12})"
    eval_candidate "$commit" "$ref"
    case $V in
      CLEAN) cache_put "$key" "$V" "$CAUSE" "$ref" ;;
      # Cached only once the mail went out, so a lost mail is retried.
      CHANGED | BROKEN) PENDING+=("$key"$'\t'"$V"$'\t'"$CAUSE"$'\t'"$ref") ;;
    esac
  fi
  tag_adv=""
  [ "$adv" -eq 0 ] || tag_adv=" (advisory)"
  tag_cached=""
  [ "$cached" -eq 0 ] || tag_cached=" [cached]"
  line="$ref ${commit:0:12} $V${CAUSE:+ ($CAUSE)}$tag_adv$tag_cached"
  REPORT_LINES+=("$line")
  log "$line"
  want_mail=0
  if [ "$ref" = dev ]; then
    # dev HEAD (a nightly candidate or `--only dev`; no tag is labelled dev)
    # moves daily: mail when its verdict differs from the last one sent,
    # on every run (cache hit or not), so a failed mail is retried and a
    # revert to an earlier sha is seen. dev-last is written after the send.
    case $V in
      CLEAN | CHANGED | BROKEN)
        prev=$(dev_last)
        if [ "$V" != "$prev" ] && { [ -n "$prev" ] || [ "$V" != CLEAN ]; }; then want_mail=1; fi
        DEV_NEW=$V
        ;;
    esac
  elif [ "$V" = CLEAN ] && [ "$adv" -eq 0 ] && [[ $ref =~ ^v[0-9] ]]; then
    # A stable release tag, tested CLEAN: mail once per tag, on every run
    # (cache hit or not), so a failed mail is retried. Recorded after the send.
    if ! awk -F'\t' -v k="$ref" '$1 == k { f = 1 } END { exit !f }' "$CLEAN_MAILED"; then
      want_mail=1
      CLEAN_NEW+=("$ref"$'\t'"$commit")
      CLEAN_TAGS+=("$ref")
    fi
  elif [ "$V" = CHANGED ] || [ "$V" = BROKEN ]; then
    # Any other candidate: mail a verdict once. Same verdict on the same
    # commit as the last one seen is a repeat (an SDK change re-tested it).
    [ "$(rec_get "$ref")" = "$commit"$'\t'"$V" ] || want_mail=1
  fi
  if [ "$ref" = dev ]; then
    : # dev has its own record (dev-last)
  elif [ "$V" != CONFIG ] && [ "$(rec_get "$ref")" != "$commit"$'\t'"$V" ]; then
    REC_NEW+=("$ref"$'\t'"$commit"$'\t'"$V")
  fi
  if [ "$want_mail" -eq 1 ]; then
    MAIL_LINES+=("$line")
    [ "$cached" -ne 0 ] || {
      failed=$(grep -E '^test .* FAILED$' "$LOGF" | sed -E 's/^test (.*) \.\.\. FAILED$/\1/' | sort -u || true)
      if [ -n "$failed" ]; then
        echo "--- failing tests ($ref)"
        echo "$failed"
      fi
      echo "--- last lines of $LOGF"
      tail -n 15 "$LOGF" || true
    } >>"$WORK/mailtail.txt"
  fi
  if [ "$adv" -eq 0 ]; then
    case $V in
      CHANGED) [ "$worst_rank" -ge 1 ] || worst_rank=1 ;;
      BROKEN) worst_rank=2 ;;
      CONFIG) cfg_fail=1 ;;
    esac
  fi
done

report=$CANARY_STATE/report-$(date -u +%Y%m%dT%H%M%SZ).txt
{
  echo "canary run $(date -u +%FT%TZ): pin $PIN_VAL, sdk ${SDK_SHA:0:12} (inputs ${SDK_KEY:0:12}), ${#CAND_REF[@]} candidate(s)"
  [ "${#REPORT_LINES[@]}" -eq 0 ] || printf '%s\n' "${REPORT_LINES[@]}"
} >"$report"
cp "$report" "$CANARY_STATE/latest.txt"

mail_failed=0
if [ "${#MAIL_LINES[@]}" -gt 0 ]; then
  subject="rbx-sdk canary: new verdicts"
  if [ "${#CLEAN_TAGS[@]}" -gt 0 ] && [ "${#CLEAN_TAGS[@]}" -eq "${#MAIL_LINES[@]}" ]; then
    clean_list=$(printf '%s, ' "${CLEAN_TAGS[@]}")
    subject="rbx-sdk canary: upstream ${clean_list%, } tested CLEAN, ready to adopt"
  fi
  {
    echo "New canary verdicts against pin $PIN_VAL:"
    echo
    printf '%s\n' "${MAIL_LINES[@]}"
    echo
    if [ "${#CLEAN_TAGS[@]}" -gt 0 ]; then
      echo "Tested CLEAN, ready to adopt:"
      for t in "${CLEAN_TAGS[@]}"; do echo "  scripts/bump-upstream.sh $t"; done
      echo
    fi
    echo "Full report: $report"
    echo
    cat "$WORK/mailtail.txt" 2>/dev/null || true
  } | notify "$subject" || mail_failed=1
fi
if [ "$mail_failed" -eq 1 ]; then
  log "mail failed: verdicts not cached, they will be retried"
  exit 30
fi
for entry in ${CLEAN_NEW[@]+"${CLEAN_NEW[@]}"}; do printf '%s\n' "$entry" >>"$CLEAN_MAILED"; done
for entry in ${REC_NEW[@]+"${REC_NEW[@]}"}; do printf '%s\n' "$entry" >>"$REC_FILE"; done
if [ -n "$DEV_NEW" ]; then printf '%s\n' "$DEV_NEW" >"$DEV_LAST"; fi
for entry in ${PENDING[@]+"${PENDING[@]}"}; do printf '%s\n' "$entry" >>"$VERDICTS"; done

if [ "$cfg_fail" -eq 1 ]; then exit 30; fi
case $worst_rank in
  0) exit 0 ;;
  1) exit 10 ;;
  *) exit 20 ;;
esac
